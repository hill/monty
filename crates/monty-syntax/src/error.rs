use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

/// One mistake, pointed at the line a reader has to change.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub message: String,
    /// Zero when there is no source position, as in a failure from the host.
    pub line: u32,
    pub hint: Option<String>,
}

impl Error {
    pub fn new(message: impl Into<String>, line: u32) -> Self {
        Error { message: message.into(), line, hint: None }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Fills in a position the raiser did not have.
    pub fn at(mut self, line: u32) -> Self {
        if self.line == 0 {
            self.line = line;
        }
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "error (line {}): {}", self.line, self.message)?;
        } else {
            write!(f, "error: {}", self.message)?;
        }
        if let Some(hint) = &self.hint {
            write!(f, "\n  try: {hint}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
