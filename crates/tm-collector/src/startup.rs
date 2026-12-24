use std::ffi::OsStr;
use std::sync::Arc;

use tm_core::{StartupSource, Switch};

/// What tells one entry from the others.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StartupKey {
    pub source: StartupSource,
    /// The name of the registry value, or of the file in the folder with its extension.
    pub name: Arc<OsStr>,
}

/// What an entry starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupFile {
    Found(Arc<OsStr>),
    /// It should be here, but is not.
    Missing(Arc<OsStr>),
    /// On another computer. Looking there could take long, and would tell that computer.
    Remote(Arc<OsStr>),
}

/// One app that starts, or would start, when the user signs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupEntry {
    pub key: StartupKey,
    /// `None` if Windows says something that this program does not understand.
    pub switch: Option<Switch>,
    pub file: StartupFile,
}

/// All entries, and the sources that could not be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartupList {
    pub entries: Vec<StartupEntry>,
    pub unread: Vec<(StartupSource, StartupError)>,
}

/// Why an entry was not turned on or off.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartupError {
    #[error("only an administrator can change this entry")]
    NeedsAdministrator,
    /// Somebody else has done it since the list was read. Nothing was written.
    #[error("the entry is already like that")]
    Already,
    #[error("the entry is not there any more")]
    Gone,
    /// Nothing was written.
    #[error("the state of the entry has an unknown meaning")]
    Unknown,
    #[error("Windows did not keep the new state")]
    NotKept,
    #[error("{call} failed with code 0x{code:08X}")]
    Windows { call: &'static str, code: i32 },
}

/// The apps that start with Windows. Can be slow, so do not call it on the UI thread.
pub trait StartupStore: Send + Sync {
    /// Reads everything anew.
    fn read(&self) -> StartupList;

    /// Turns an entry on or off, for the next time the user signs in.
    ///
    /// Looks at the entry again first, and once more afterwards. Never changes the entry itself,
    /// only the value in which Windows keeps whether it is on.
    ///
    /// # Errors
    ///
    /// [`StartupError::NeedsAdministrator`] for an entry of every user, unless this program runs
    /// as an administrator.
    fn set(&self, key: &StartupKey, switch: Switch) -> Result<(), StartupError>;
}
