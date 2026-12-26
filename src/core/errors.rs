use std::fmt;

/// The exit code an error maps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Invalid or missing configuration: exit 1.
    Config,
    /// An image could not be read or decoded: exit 2.
    Image,
    /// The sprites do not fit into the atlas constraints: exit 2.
    Pack,
    /// Files could not be written: exit 2.
    Output,
    /// `--check` found stale artifacts: exit 3.
    CheckFailed,
}

/// An error carrying an exit code and an optional hint for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JtpError {
    pub kind: ErrorKind,
    pub message: String,
    pub hint: Option<String>,
}

impl JtpError {
    pub fn config(message: impl Into<String>) -> Self {
        Self::with_hint(ErrorKind::Config, message, None)
    }

    pub fn config_with_hint(message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self::with_hint(ErrorKind::Config, message, Some(hint.into()))
    }

    pub fn image(message: impl Into<String>) -> Self {
        Self::with_hint(ErrorKind::Image, message, None)
    }

    pub fn image_with_hint(message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self::with_hint(ErrorKind::Image, message, Some(hint.into()))
    }

    pub fn pack(message: impl Into<String>) -> Self {
        Self::with_hint(ErrorKind::Pack, message, None)
    }

    pub fn pack_with_hint(message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self::with_hint(ErrorKind::Pack, message, Some(hint.into()))
    }

    pub fn output(message: impl Into<String>) -> Self {
        Self::with_hint(ErrorKind::Output, message, None)
    }

    pub fn check_failed(message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self::with_hint(ErrorKind::CheckFailed, message, Some(hint.into()))
    }

    fn with_hint(kind: ErrorKind, message: impl Into<String>, hint: Option<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            hint,
        }
    }

    pub fn exit_code(&self) -> i32 {
        match self.kind {
            ErrorKind::Config => 1,
            ErrorKind::Image | ErrorKind::Pack | ErrorKind::Output => 2,
            ErrorKind::CheckFailed => 3,
        }
    }
}

impl fmt::Display for JtpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(hint) = &self.hint {
            write!(f, "\nhint: {hint}")?;
        }
        Ok(())
    }
}

impl std::error::Error for JtpError {}
