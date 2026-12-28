use std::fmt;
use std::path::PathBuf;

#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    /// A database file with a migration newer than this program knows.
    TooNew {
        found: u32,
        known: u32,
        /// The newest backup that this program can open.
        backup: Option<PathBuf>,
    },
    /// The database cannot open until the owner acts. It did not change.
    Blocked {
        why: String,
        next: String,
    },
    /// The writer thread is gone.
    Closed,
    Other(String),
}

impl Error {
    /// What happened and what the owner does next, for an error that stays the same at each
    /// new open until the owner acts.
    pub fn blocked(&self) -> Option<(String, String)> {
        match self {
            Error::TooNew {
                found,
                known,
                backup,
            } => Some((
                format!(
                    "A newer version of AgentSI wrote your data (schema {found}), and this version reads only up to schema {known}. Nothing changed."
                ),
                match backup {
                    Some(file) => format!(
                        "Install the newer version again, or go back to the backup {}. The guide page \"Go back to the previous version\" has the steps.",
                        file.display()
                    ),
                    None => "Install the newer version again. There is no backup that this version can open.".into(),
                },
            )),
            Error::Blocked { why, next } => Some((why.clone(), next.clone())),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sqlite(e) => write!(f, "sqlite: {e}"),
            Error::Io(e) => write!(f, "{e}"),
            Error::TooNew { .. } | Error::Blocked { .. } => {
                let (why, next) = self.blocked().unwrap_or_default();
                write!(f, "{why} {next}")
            }
            Error::Closed => write!(f, "the store writer has stopped"),
            Error::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::Sqlite(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}
