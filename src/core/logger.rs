/// UI contract used by the pipeline and the commands; the console decides where the text goes.
pub trait Logger: Send + Sync {
    fn debug(&self, message: &str);
    /// Human-readable progress and report lines (stderr, silenced by `--quiet`).
    fn info(&self, message: &str);
    fn warn(&self, message: &str);
    /// Always printed; `hint` is rendered as a second, dimmed line.
    fn error(&self, message: &str, hint: Option<&str>);
    /// Machine-readable output (stdout), never silenced.
    fn output(&self, message: &str);
    /// Single-line progress indicator; `done == total` finishes the line.
    fn progress(&self, done: usize, total: usize, label: &str);
}

pub struct SilentLogger;

impl Logger for SilentLogger {
    fn debug(&self, _message: &str) {}
    fn info(&self, _message: &str) {}
    fn warn(&self, _message: &str) {}
    fn error(&self, _message: &str, _hint: Option<&str>) {}
    fn output(&self, _message: &str) {}
    fn progress(&self, _done: usize, _total: usize, _label: &str) {}
}
