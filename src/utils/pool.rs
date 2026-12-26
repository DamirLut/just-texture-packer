use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::core::errors::JtpError;

/// Runs `mapper` over `items` on at most `limit` threads, keeping the input order.
/// The first error stops the queue and is the one returned.
pub fn map_limit<T, R, F>(items: Vec<T>, limit: usize, mapper: F) -> Result<Vec<R>, JtpError>
where
    F: Fn(T, usize) -> Result<R, JtpError> + Sync,
    T: Send,
    R: Send,
{
    let total = items.len();
    if total == 0 {
        return Ok(Vec::new());
    }
    let queue = Mutex::new(items.into_iter().collect::<VecDeque<T>>());
    let next = AtomicUsize::new(0);
    let results = Mutex::new((0..total).map(|_| None).collect::<Vec<Option<R>>>());
    let first_error: Mutex<Option<JtpError>> = Mutex::new(None);

    std::thread::scope(|scope| {
        for _ in 0..limit.clamp(1, total) {
            scope.spawn(|| {
                loop {
                    if lock(&first_error).is_some() {
                        break;
                    }
                    // Take the item and its slot number under one lock, so index and item stay paired.
                    let (item, index) = {
                        let mut queue = lock(&queue);
                        let Some(item) = queue.pop_front() else { break };
                        (item, next.fetch_add(1, Ordering::Relaxed))
                    };
                    match mapper(item, index) {
                        Ok(value) => lock(&results)[index] = Some(value),
                        Err(error) => {
                            let mut slot = lock(&first_error);
                            if slot.is_none() {
                                *slot = Some(error);
                            }
                            break;
                        }
                    }
                }
            });
        }
    });

    if let Some(error) = lock(&first_error).take() {
        return Err(error);
    }
    let mut results = lock(&results);
    Ok(std::mem::take(&mut *results)
        .into_iter()
        .flatten()
        .collect())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::errors::ErrorKind;

    #[test]
    fn keeps_the_input_order_and_returns_the_first_error() {
        let values =
            map_limit((1..=200).collect(), 8, |value: u32, _| Ok(value as usize)).expect("all ok");
        assert_eq!(values, (1..=200).collect::<Vec<usize>>());

        let failed = map_limit((1..=50).collect(), 4, |value: u32, _| {
            if value % 7 == 0 {
                Err(JtpError::config(format!("seven: {value}")))
            } else {
                Ok(value)
            }
        })
        .unwrap_err();
        assert_eq!(failed.kind, ErrorKind::Config);
        assert!(failed.message.starts_with("seven: "));

        assert_eq!(
            map_limit(Vec::<u8>::new(), 8, |_, _| Ok(0)).unwrap(),
            Vec::<u8>::new()
        );
    }
}
