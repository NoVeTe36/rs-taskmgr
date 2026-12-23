use std::collections::HashMap;
use std::ffi::c_void;

use tm_collector::{Closing, ControlError, Left, Priority, ProcessControl, SourceError};
use tm_core::{ProcessKey, RawProcess, family, find_parents, is_system};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, HANDLE, HWND, LPARAM, NTSTATUS, STATUS_ACCESS_DENIED,
    STATUS_PROCESS_IS_TERMINATING, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass,
    HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, IsProcessCritical, NORMAL_PRIORITY_CLASS,
    PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS, PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, SetPriorityClass, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetShellWindow, GetWindow, GetWindowLongW,
    GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PCSTR, s, w};

use crate::process::{OpenError, Process, is_elevated};
use crate::processes::ProcessReader;

/// What a process ended by [`WindowsControl`] returns, the same as with Task Manager.
const EXIT_CODE: u32 = 1;
/// How long to wait for a process to be gone after Windows agreed to end it.
const END_WAIT_MS: u32 = 2000;
/// How often to look for processes that a tree has started meanwhile.
const TREE_ROUNDS: usize = 3;

/// Ends, suspends and prioritises processes, with only the rights that each needs.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsControl;

impl ProcessControl for WindowsControl {
    fn close(&self, key: ProcessKey) -> Result<Closing, ControlError> {
        // Open until the end, so that the id cannot go to another process in between.
        let process = open(key, PROCESS_ACCESS_RIGHTS::default())?;
        refuse_critical(&process)?;
        let windows = main_windows(key.pid)?;
        let mut result = Ok(());
        for &window in &windows {
            // SAFETY: only queues a message. A window that is gone by now makes it fail.
            let posted = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            result = result.and(posted);
        }
        result.map_err(failed("PostMessageW"))?;
        Ok(if windows.is_empty() {
            Closing::NoWindow
        } else {
            Closing::Asked
        })
    }

    fn terminate(&self, key: ProcessKey) -> Result<(), ControlError> {
        let process = open(key, PROCESS_TERMINATE)?;
        refuse_critical(&process)?;
        terminate(&process)
    }

    fn terminate_tree(&self, root: ProcessKey, spared: &[u32]) -> Vec<Left> {
        let mut tree = Tree::new(root);
        for _ in 0..TREE_ROUNDS {
            match tree.end_newcomers(spared) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) => {
                    tree.left.push(Left { key: root, error });
                    break;
                }
            }
        }
        tree.left
    }

    fn is_running(&self, key: ProcessKey) -> bool {
        !matches!(
            open(key, PROCESS_ACCESS_RIGHTS::default()),
            Err(ControlError::Gone)
        )
    }

    fn can_suspend(&self) -> bool {
        ntdll(SUSPEND).is_some() && ntdll(RESUME).is_some()
    }

    fn suspend(&self, key: ProcessKey) -> Result<(), ControlError> {
        let process = open(key, PROCESS_SUSPEND_RESUME)?;
        refuse_critical(&process)?;
        call_ntdll(SUSPEND, "NtSuspendProcess", &process)
    }

    fn resume(&self, key: ProcessKey) -> Result<(), ControlError> {
        let process = open(key, PROCESS_SUSPEND_RESUME)?;
        call_ntdll(RESUME, "NtResumeProcess", &process)
    }

    fn priority(&self, key: ProcessKey) -> Result<Option<Priority>, ControlError> {
        read_priority(&open(key, PROCESS_ACCESS_RIGHTS::default())?)
    }

    fn set_priority(&self, key: ProcessKey, priority: Priority) -> Result<(), ControlError> {
        let process = open(key, PROCESS_SET_INFORMATION)?;
        // SAFETY: the handle is open with the right to change the priority.
        unsafe { SetPriorityClass(process.handle(), class(priority)) }
            .map_err(failed("SetPriorityClass"))?;
        if read_priority(&process)? == Some(priority) {
            Ok(())
        } else {
            Err(ControlError::Windows {
                call: "SetPriorityClass",
                code: 0,
            })
        }
    }
}

/// Opens a process that is still running. One that ended stays known while anyone has it open.
fn open(key: ProcessKey, rights: PROCESS_ACCESS_RIGHTS) -> Result<Process, ControlError> {
    if key.pid == 0 {
        // The time that processors were idle. There is nothing to open.
        return Err(ControlError::Protected);
    }
    let process =
        Process::open_for(key, rights | PROCESS_SYNCHRONIZE).map_err(|error| match error {
            OpenError::Gone => ControlError::Gone,
            OpenError::Windows { call, source } => failed(call)(source),
        })?;
    if has_ended(&process, 0) {
        return Err(ControlError::Gone);
    }
    Ok(process)
}

fn failed(call: &'static str) -> impl FnOnce(windows::core::Error) -> ControlError {
    move |source| {
        if source.code() == ERROR_ACCESS_DENIED.to_hresult() {
            return denied();
        }
        ControlError::Windows {
            call,
            code: source.code().0,
        }
    }
}

/// Why Windows said no: being an administrator would help, unless this already runs as one.
fn denied() -> ControlError {
    if is_elevated().unwrap_or(false) {
        ControlError::Protected
    } else {
        ControlError::NeedsAdministrator
    }
}

fn has_ended(process: &Process, wait_ms: u32) -> bool {
    // SAFETY: the handle is open, with the right to wait for it.
    unsafe { WaitForSingleObject(process.handle(), wait_ms) == WAIT_OBJECT_0 }
}

/// Fails also if Windows does not say: the cost of being wrong is a blue screen.
fn refuse_critical(process: &Process) -> Result<(), ControlError> {
    let mut critical = BOOL::default();
    // SAFETY: the handle is open and `critical` is live.
    unsafe { IsProcessCritical(process.handle(), &mut critical) }
        .map_err(failed("IsProcessCritical"))?;
    if critical.as_bool() {
        Err(ControlError::Critical)
    } else {
        Ok(())
    }
}

fn terminate(process: &Process) -> Result<(), ControlError> {
    // SAFETY: the handle is open with the right to end the process.
    let result = unsafe { TerminateProcess(process.handle(), EXIT_CODE) };
    // Fails if the process is already on its way out, which is just as good.
    if has_ended(process, END_WAIT_MS) {
        return Ok(());
    }
    result.map_err(failed("TerminateProcess"))?;
    Err(ControlError::StillRunning)
}

/// A process with all that it started, while it is being ended.
struct Tree {
    root: ProcessKey,
    /// Every member so far. Stays when the process has ended, to find the children it leaves.
    members: HashMap<ProcessKey, RawProcess>,
    /// Keeps the ids of the members from going to other processes, whose children would then look
    /// like members.
    held: Vec<Process>,
    reader: ProcessReader,
    left: Vec<Left>,
}

impl Tree {
    fn new(root: ProcessKey) -> Self {
        Self {
            root,
            members: HashMap::new(),
            held: Vec::new(),
            reader: ProcessReader::default(),
            left: Vec::new(),
        }
    }

    /// Ends the members that were not known yet, and returns how many there were.
    ///
    /// Fails before it ends any if Windows needs one of them.
    fn end_newcomers(&mut self, spared: &[u32]) -> Result<usize, ControlError> {
        let mut running = Vec::new();
        self.reader
            .read(&mut running)
            .map_err(|error| match error {
                SourceError::Windows { call, code } => ControlError::Windows { call, code },
                _ => ControlError::Windows {
                    call: "NtQuerySystemInformation",
                    code: 0,
                },
            })?;
        let mut all: HashMap<_, _> = running.into_iter().map(|p| (p.key, p)).collect();
        all.extend(self.members.iter().map(|(key, p)| (*key, p.clone())));
        if !all.contains_key(&self.root) {
            return Err(ControlError::Gone);
        }
        let parents = find_parents(&all.values().cloned().collect::<Vec<_>>());
        let mut newcomers = Vec::new();
        for key in family(&parents, self.root) {
            if self.members.contains_key(&key) {
                continue;
            }
            if let Some(process) = all.remove(&key) {
                self.members.insert(key, process);
            }
            if spared.contains(&key.pid) || is_system(key) {
                continue;
            }
            let process = open(key, PROCESS_TERMINATE).and_then(|process| {
                refuse_critical(&process)?;
                Ok(process)
            });
            match process {
                Err(error @ ControlError::Critical) => return Err(error),
                process => newcomers.push((key, process)),
            }
        }
        let count = newcomers.len();
        for (key, process) in newcomers {
            let result = process.and_then(|process| {
                let result = terminate(&process);
                self.held.push(process);
                result
            });
            match result {
                Ok(()) | Err(ControlError::Gone) => {}
                Err(error) => self.left.push(Left { key, error }),
            }
        }
        Ok(count)
    }
}

struct Search {
    pid: u32,
    found: Vec<HWND>,
}

/// The windows of a process that its user sees as such.
///
/// Leaves out the desktop, the taskbar and other tool windows: closing those of Explorer asks
/// whether to shut down the computer. Dialogs belong to another window, which decides about them.
fn main_windows(pid: u32) -> Result<Vec<HWND>, ControlError> {
    let mut search = Search {
        pid,
        found: Vec::new(),
    };
    let pointer = LPARAM((&raw mut search) as isize);
    // SAFETY: `add_window` gets the pointer to `search`, which nothing else uses until this
    // returns.
    unsafe { EnumWindows(Some(add_window), pointer) }.map_err(failed("EnumWindows"))?;
    Ok(search.found)
}

/// # Safety
///
/// `search` must point to a [`Search`] that nothing else uses during the call.
unsafe extern "system" fn add_window(window: HWND, search: LPARAM) -> BOOL {
    // SAFETY: the caller promises it.
    let search = unsafe { &mut *(search.0 as *mut Search) };
    let mut pid = 0;
    // SAFETY: `pid` is live. All of these only look the window up, and allow for one that is gone.
    let is_main = unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        pid == search.pid
            && IsWindowVisible(window).as_bool()
            && GetWindow(window, GW_OWNER).is_err()
            && GetWindowLongW(window, GWL_EXSTYLE).cast_unsigned() & WS_EX_TOOLWINDOW.0 == 0
            && window != GetShellWindow()
    };
    if is_main {
        search.found.push(window);
    }
    true.into()
}

/// Not in any header, but the same since Windows XP, and what other task managers use.
type ActOnProcess = unsafe extern "system" fn(HANDLE) -> NTSTATUS;
const SUSPEND: PCSTR = s!("NtSuspendProcess");
const RESUME: PCSTR = s!("NtResumeProcess");

fn ntdll(name: PCSTR) -> Option<ActOnProcess> {
    // SAFETY: both names are static texts, and ntdll stays loaded as long as the process.
    let function = unsafe { GetProcAddress(GetModuleHandleW(w!("ntdll.dll")).ok()?, name) }?;
    let function = function as *const c_void;
    // SAFETY: only called with the two names above, and both functions have this signature.
    Some(unsafe { std::mem::transmute::<*const c_void, ActOnProcess>(function) })
}

fn call_ntdll(name: PCSTR, call: &'static str, process: &Process) -> Result<(), ControlError> {
    let code = |status: NTSTATUS| ControlError::Windows {
        call,
        code: status.0,
    };
    let act = ntdll(name).ok_or(code(NTSTATUS::default()))?;
    // SAFETY: the handle is open with the right to suspend and resume.
    match unsafe { act(process.handle()) } {
        status if status.is_ok() => Ok(()),
        STATUS_PROCESS_IS_TERMINATING => Err(ControlError::Gone),
        STATUS_ACCESS_DENIED => Err(denied()),
        status => Err(code(status)),
    }
}

fn read_priority(process: &Process) -> Result<Option<Priority>, ControlError> {
    // SAFETY: the handle is open.
    let class = PROCESS_CREATION_FLAGS(unsafe { GetPriorityClass(process.handle()) });
    if class.0 == 0 {
        return Err(failed("GetPriorityClass")(
            windows::core::Error::from_thread(),
        ));
    }
    Ok(match class {
        IDLE_PRIORITY_CLASS => Some(Priority::Low),
        BELOW_NORMAL_PRIORITY_CLASS => Some(Priority::BelowNormal),
        NORMAL_PRIORITY_CLASS => Some(Priority::Normal),
        ABOVE_NORMAL_PRIORITY_CLASS => Some(Priority::AboveNormal),
        HIGH_PRIORITY_CLASS => Some(Priority::High),
        _ => None,
    })
}

fn class(priority: Priority) -> PROCESS_CREATION_FLAGS {
    match priority {
        Priority::Low => IDLE_PRIORITY_CLASS,
        Priority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
        Priority::Normal => NORMAL_PRIORITY_CLASS,
        Priority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        Priority::High => HIGH_PRIORITY_CLASS,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

    use std::ffi::OsStr;

    use tm_collector::SystemSource;
    use tm_core::RawSample;

    use super::*;
    use crate::WindowsSource;

    /// Only asks Windows about the process, and does nothing to it.
    #[test]
    fn critical_process_is_refused() {
        let mut sample = RawSample::default();
        WindowsSource::new().unwrap().sample(&mut sample).unwrap();
        let mut found = sample.processes.iter();
        let csrss = found.find(|process| *process.name == *OsStr::new("csrss.exe"));
        let Ok(process) = Process::open(csrss.unwrap().key) else {
            panic!("cannot open csrss.exe");
        };
        assert_eq!(refuse_critical(&process), Err(ControlError::Critical));
    }

    #[test]
    fn own_process_is_not_critical() {
        let (key, _) = crate::process::this_process().unwrap();
        let process = open(key, PROCESS_ACCESS_RIGHTS::default()).unwrap();
        assert_eq!(refuse_critical(&process), Ok(()));
    }
}
