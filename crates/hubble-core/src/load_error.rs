use std::fmt;
use std::path::{Path, PathBuf};

/// Why a data file could not be loaded, with the file and line when known.
///
/// # Examples
///
/// ```
/// use hubble_core::GeneTable;
///
/// let error = GeneTable::parse("chr1\tgene\n").unwrap_err();
/// assert_eq!(error.to_string(), "line 1: expected 7 fields, found 2");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadError {
    path: Option<PathBuf>,
    line: Option<usize>,
    message: String,
}

impl LoadError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        LoadError {
            path: None,
            line: None,
            message: message.into(),
        }
    }

    pub(crate) fn at_line(line: usize, message: impl Into<String>) -> Self {
        LoadError {
            line: Some(line),
            ..LoadError::new(message)
        }
    }

    pub(crate) fn in_file(self, path: &Path) -> Self {
        LoadError {
            path: Some(path.to_owned()),
            ..self
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.path, self.line) {
            (Some(path), Some(line)) => write!(f, "{}:{line}: ", path.display())?,
            (Some(path), None) => write!(f, "{}: ", path.display())?,
            (None, Some(line)) => write!(f, "line {line}: ")?,
            (None, None) => {}
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for LoadError {}
