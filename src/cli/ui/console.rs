use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::theme::Style;
use crate::core::logger::Logger;

/// Where the console logger writes to.
pub struct ConsoleIo {
    pub stdout: Box<dyn Write + Send>,
    pub stderr: Box<dyn Write + Send>,
    /// Whether ANSI styling and single-line progress are allowed.
    pub is_tty: bool,
}

impl ConsoleIo {
    pub fn stdio() -> Self {
        Self {
            stdout: Box::new(std::io::stdout()),
            stderr: Box::new(std::io::stderr()),
            is_tty: std::io::stderr().is_terminal(),
        }
    }
}

/// The only place that writes to the console: reports and diagnostics go to stderr,
/// machine-readable output to stdout.
pub struct ConsoleLogger {
    stdout: Mutex<Box<dyn Write + Send>>,
    stderr: Mutex<Box<dyn Write + Send>>,
    is_tty: bool,
    verbose: bool,
    quiet: bool,
    progress_active: AtomicBool,
    pub style: Style,
}

impl ConsoleLogger {
    pub fn new(io: ConsoleIo) -> Self {
        Self {
            style: Style::new(io.is_tty),
            stdout: Mutex::new(io.stdout),
            stderr: Mutex::new(io.stderr),
            is_tty: io.is_tty,
            verbose: false,
            quiet: false,
            progress_active: AtomicBool::new(false),
        }
    }

    pub fn stdio() -> Self {
        Self::new(ConsoleIo::stdio())
    }

    pub fn set_verbosity(&mut self, verbose: bool, quiet: bool) {
        self.verbose = verbose;
        self.quiet = quiet;
    }

    fn with_stderr(&self, clear_progress: bool, chunk: &str) {
        let mut stderr = self.stderr.lock().unwrap_or_else(PoisonError::into_inner);
        if clear_progress && self.progress_active.load(Ordering::Relaxed) && self.is_tty {
            let _ = stderr.write_all(b"\r\x1b[K");
            self.progress_active.store(false, Ordering::Relaxed);
        }
        let _ = stderr.write_all(chunk.as_bytes());
        let _ = stderr.flush();
    }
}

impl Logger for ConsoleLogger {
    fn debug(&self, message: &str) {
        if self.verbose {
            self.with_stderr(
                true,
                &format!("{}\n", self.style.dim(&format!("• {message}"))),
            );
        }
    }

    fn info(&self, message: &str) {
        if !self.quiet {
            let text = if message.ends_with('\n') {
                message.to_string()
            } else {
                format!("{message}\n")
            };
            self.with_stderr(true, &text);
        }
    }

    fn warn(&self, message: &str) {
        self.with_stderr(
            true,
            &format!("{} {message}\n", self.style.yellow("warning")),
        );
    }

    fn error(&self, message: &str, hint: Option<&str>) {
        self.with_stderr(true, &format!("{} {message}\n", self.style.red("error")));
        if let Some(hint) = hint {
            self.with_stderr(
                false,
                &format!("{}\n", self.style.dim(&format!("hint: {hint}"))),
            );
        }
    }

    fn output(&self, message: &str) {
        let text = if message.ends_with('\n') {
            message.to_string()
        } else {
            format!("{message}\n")
        };
        let mut stdout = self.stdout.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
    }

    fn progress(&self, done: usize, total: usize, label: &str) {
        if !self.is_tty || self.quiet {
            return;
        }
        let mut stderr = self.stderr.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = stderr
            .write_all(format!("\r{} {done}/{total}\x1b[K", self.style.dim(label)).as_bytes());
        let finished = done >= total;
        self.progress_active.store(!finished, Ordering::Relaxed);
        if finished {
            let _ = stderr.write_all(b"\n");
        }
        let _ = stderr.flush();
    }
}

/// In-memory console for tests.
#[derive(Clone, Default)]
pub struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl SharedBuffer {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }
}

impl Write for SharedBuffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An in-memory console: `(logger, stdout, stderr)`.
pub fn fake_io(is_tty: bool) -> (ConsoleLogger, SharedBuffer, SharedBuffer) {
    let stdout = SharedBuffer::default();
    let stderr = SharedBuffer::default();
    let logger = ConsoleLogger::new(ConsoleIo {
        stdout: Box::new(stdout.clone()),
        stderr: Box::new(stderr.clone()),
        is_tty,
    });
    (logger, stdout, stderr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_and_warnings_go_to_stderr() {
        let (logger, out, err) = fake_io(false);
        logger.info("packed");
        logger.warn("careful");
        assert!(out.text().is_empty());
        assert!(err.text().contains("packed\n"));
        assert!(err.text().contains("careful\n"));
    }

    #[test]
    fn output_goes_to_stdout_once_with_a_trailing_newline() {
        let (logger, out, err) = fake_io(false);
        logger.output("{\"a\":1}");
        logger.output("done\n");
        assert_eq!(out.text(), "{\"a\":1}\ndone\n");
        assert!(err.text().is_empty());
    }

    #[test]
    fn quiet_suppresses_info_but_keeps_warnings_errors_and_stdout() {
        let (mut logger, out, err) = fake_io(false);
        logger.set_verbosity(false, true);
        logger.info("hidden");
        logger.warn("warning");
        logger.error("boom", Some("try again"));
        logger.output("json");
        assert!(!err.text().contains("hidden"));
        assert!(err.text().contains("warning"));
        assert!(err.text().contains("error boom"));
        assert!(err.text().contains("hint: try again"));
        assert_eq!(out.text(), "json\n");
    }

    #[test]
    fn verbose_enables_debug() {
        let (quiet, _, quiet_err) = fake_io(false);
        quiet.debug("nope");
        assert!(quiet_err.text().is_empty());

        let (mut logger, _, err) = fake_io(false);
        logger.set_verbosity(true, false);
        logger.debug("hello");
        assert!(err.text().contains("hello"));
    }

    #[test]
    fn progress_is_only_drawn_on_a_tty() {
        let (plain, _, plain_err) = fake_io(false);
        plain.progress(1, 2, "decoding");
        assert!(plain_err.text().is_empty());

        let (logger, _, err) = fake_io(true);
        logger.progress(1, 2, "decoding");
        logger.progress(2, 2, "decoding");
        assert!(err.text().contains("1/2"));
        assert!(err.text().contains("2/2"));
        assert!(err.text().ends_with('\n'));
    }

    #[test]
    fn a_report_line_replaces_the_progress_line() {
        let (logger, _, err) = fake_io(true);
        logger.progress(1, 2, "decoding");
        logger.warn("careful");
        assert!(err.text().contains("\r\x1b[K"));
    }

    #[test]
    fn colors_depend_on_the_tty() {
        assert_eq!(fake_io(false).0.style.green("ok"), "ok");
        assert_eq!(fake_io(true).0.style.green("ok"), "\x1b[32mok\x1b[0m");
    }
}
