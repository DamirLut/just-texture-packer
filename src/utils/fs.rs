use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::core::errors::JtpError;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn file_exists(path: &Path) -> bool {
    path.is_file()
}

pub fn is_directory(path: &Path) -> bool {
    fs::metadata(path)
        .map(|info| info.is_dir())
        .unwrap_or(false)
}

/// `0` for a missing file, like `Bun.file(path).size`.
pub fn file_size(path: &Path) -> u64 {
    fs::metadata(path).map(|info| info.len()).unwrap_or(0)
}

pub fn read_bytes(path: &Path) -> Result<Vec<u8>, JtpError> {
    fs::read(path)
        .map_err(|error| JtpError::output(format!("Cannot read {}: {error}", path.display())))
}

pub fn ensure_dir(path: &Path) -> Result<(), JtpError> {
    fs::create_dir_all(path)
        .map_err(|error| JtpError::output(format!("Cannot create {}: {error}", path.display())))
}

pub fn remove_file(path: &Path) -> Result<(), JtpError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(JtpError::output(format!(
            "Cannot remove {}: {error}",
            path.display()
        ))),
    }
}

/// Writes through a temporary file + rename, so readers never see a half-written atlas.
pub fn write_file_atomic(path: &Path, contents: &[u8]) -> Result<(), JtpError> {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".tmp-{}-{}", std::process::id(), counter));
    let temp = PathBuf::from(name);
    let cannot_write = |error: std::io::Error| {
        JtpError::output(format!("Cannot write {}: {error}", path.display()))
    };
    let written = ensure_dir(path.parent().unwrap_or(Path::new("")))
        .and_then(|()| fs::write(&temp, contents).map_err(cannot_write))
        .and_then(|()| fs::rename(&temp, path).map_err(cannot_write));
    if let Err(error) = written {
        let _ = fs::remove_file(&temp);
        return Err(JtpError::output(format!(
            "Cannot write {}: {error}",
            path.display()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_the_previous_file_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("jtp-fs-test-{}", std::process::id()));
        let path = dir.join("nested").join("file.txt");
        write_file_atomic(&path, b"one").expect("first write");
        write_file_atomic(&path, b"two").expect("second write");
        assert_eq!(fs::read_to_string(&path).expect("read"), "two");
        assert_eq!(
            fs::read_dir(path.parent().expect("parent"))
                .expect("dir")
                .count(),
            1
        );
        let _ = fs::remove_dir_all(dir);
    }
}
