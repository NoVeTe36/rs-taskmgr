use std::ffi::OsString;
use std::fmt;

use tm_core::{ProcessKey, RawSample};

/// Reads all processes and the whole-machine counters.
pub trait SystemSource: Send {
    /// Overwrites everything in `sample`, reusing its memory. On error its content is not usable.
    ///
    /// # Errors
    ///
    /// [`SourceError::Unsupported`] if trying again cannot help.
    fn sample(&mut self, sample: &mut RawSample) -> Result<(), SourceError>;
}

/// Makes the source. Runs on the sampling thread, because opening can take a while too.
pub type OpenSource = Box<dyn FnOnce() -> Result<Box<dyn SystemSource>, SourceError> + Send>;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    /// This version of Windows does not work the way the source needs.
    #[error("this version of Windows is not supported: {reason}")]
    Unsupported { reason: String },
    #[error("{call} failed with code 0x{code:08X}")]
    Windows { call: &'static str, code: i32 },
    /// A bug ended the sampling thread. There will be no more samples.
    #[error("the sampling thread stopped unexpectedly")]
    Stopped,
}

/// What is read about one process only when somebody asks.
#[derive(Clone, PartialEq, Eq)]
pub struct Details {
    pub command_line: OsString,
    pub is_32_bit: bool,
}

/// Leaves out the command line: it can hold passwords, and debug output ends up in logs.
impl fmt::Debug for Details {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Details")
            .field("is_32_bit", &self.is_32_bit)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DetailsError {
    #[error("only an administrator can read this process")]
    NeedsAdministrator,
    #[error("Windows protects this process, even from administrators")]
    Protected,
    #[error("the process has ended")]
    Gone,
    #[error("{call} failed with code 0x{code:08X}")]
    Windows { call: &'static str, code: i32 },
}

/// Reads [`Details`]. Can be slow, so do not call it on the UI thread.
pub trait ProcessDetails: Send + Sync {
    /// # Errors
    ///
    /// [`DetailsError::Gone`] also when another process has taken over the process id.
    fn details(&self, key: ProcessKey) -> Result<Details, DetailsError>;
}
