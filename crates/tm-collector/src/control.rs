use tm_core::ProcessKey;

/// What a process answered to a request to close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    /// It has a window and now knows. It may ask the user something, or do nothing.
    Asked,
    /// There is no window to ask. Only [`ProcessControl::terminate`] can end it.
    NoWindow,
}

/// How much processor time a process gets when others want it too.
///
/// Leaves out realtime, which can keep the mouse and keyboard from working.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Low,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ControlError {
    #[error("only an administrator can do this to the process")]
    NeedsAdministrator,
    #[error("Windows protects this process, even from administrators")]
    Protected,
    /// Windows stops with a blue screen when such a process ends.
    #[error("Windows cannot run without this process")]
    Critical,
    #[error("the process has ended")]
    Gone,
    /// Windows accepted the request, but something keeps the process, such as a driver.
    #[error("the process has not ended yet")]
    StillRunning,
    #[error("{call} failed with code 0x{code:08X}")]
    Windows { call: &'static str, code: i32 },
}

/// Why the program could not get administrator rights.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ElevateError {
    /// The user said no. Nothing has changed.
    #[error("the user did not give administrator rights")]
    Cancelled,
    #[error("{call} failed with code 0x{code:08X}")]
    Windows { call: &'static str, code: i32 },
}

/// A process that is still there after it was told to end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub key: ProcessKey,
    pub error: ControlError,
}

/// Acts on one process. Can be slow, so do not call it on the UI thread.
///
/// Every method fails with [`ControlError::Gone`], and touches nothing, when another process has
/// taken over the process id.
pub trait ProcessControl: Send + Sync {
    /// Asks every window of the process to close, as its close button does. Does not wait.
    ///
    /// # Errors
    ///
    /// [`ControlError::Critical`] for a process that Windows needs.
    fn close(&self, key: ProcessKey) -> Result<Closing, ControlError>;

    /// Ends the process at once. Unsaved work is lost.
    ///
    /// # Errors
    ///
    /// [`ControlError::Critical`] for a process that Windows needs, and
    /// [`ControlError::StillRunning`] if the process is not gone after a short wait.
    fn terminate(&self, key: ProcessKey) -> Result<(), ControlError>;

    /// Ends the process and all that it started, directly or not, also what they start meanwhile.
    ///
    /// Leaves out the processes with an id in `spared`. Returns what is left and why. Touches
    /// nothing if Windows needs any of them.
    fn terminate_tree(&self, root: ProcessKey, spared: &[u32]) -> Vec<Left>;

    /// Whether the process has not ended yet. Also `true` if Windows does not say.
    fn is_running(&self, key: ProcessKey) -> bool;

    /// Whether this version of Windows can suspend a process.
    fn can_suspend(&self) -> bool;

    /// Stops every thread until as many calls to [`resume`](Self::resume).
    ///
    /// # Errors
    ///
    /// [`ControlError::Critical`] for a process that Windows needs.
    fn suspend(&self, key: ProcessKey) -> Result<(), ControlError>;

    /// # Errors
    ///
    /// As every method here.
    fn resume(&self, key: ProcessKey) -> Result<(), ControlError>;

    /// The priority now, or `None` if it is realtime.
    ///
    /// # Errors
    ///
    /// As every method here.
    fn priority(&self, key: ProcessKey) -> Result<Option<Priority>, ControlError>;

    /// Sets the priority, and makes sure that Windows took it.
    ///
    /// # Errors
    ///
    /// As every method here.
    fn set_priority(&self, key: ProcessKey, priority: Priority) -> Result<(), ControlError>;
}
