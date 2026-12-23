use std::ffi::OsStr;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use tm_collector::ElevateError;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows::Win32::Foundation::{ERROR_CANCELLED, GetLastError, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_DEBUG_NAME,
    SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, PROCESS_BASIC_INFORMATION,
    WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Error, HSTRING, PCWSTR, w};

use crate::explorer::Com;

/// An elevated run of this program.
#[derive(Debug)]
pub struct Elevated(Option<OwnedHandle>);

impl Elevated {
    /// Waits for its end, and returns its exit code.
    ///
    /// # Errors
    ///
    /// If Windows does not tell.
    pub fn wait(self) -> Result<u32, ElevateError> {
        let Some(process) = self.0 else {
            return Err(ElevateError::Windows {
                call: "ShellExecuteExW",
                code: 0,
            });
        };
        let handle = HANDLE(process.as_raw_handle());
        let mut code = 0;
        // SAFETY: `process` keeps the handle open until the end, and `code` is live.
        unsafe {
            WaitForSingleObject(handle, INFINITE);
            GetExitCodeProcess(handle, &mut code)
        }
        .map_err(|error| failed("GetExitCodeProcess", &error))?;
        Ok(code)
    }
}

/// Starts this program again as an administrator, once the user has said yes to Windows.
///
/// Waits for that answer, so do not call it on the UI thread. Call it on a thread without COM.
/// `arguments` go on the command line as they are, so none may need quotes.
///
/// # Errors
///
/// [`ElevateError::Cancelled`] if the user said no.
pub fn run_elevated(arguments: &[String]) -> Result<Elevated, ElevateError> {
    let program = std::env::current_exe().map_err(|error| ElevateError::Windows {
        call: "GetModuleFileNameW",
        code: error.raw_os_error().unwrap_or_default(),
    })?;
    let _com = Com::start().map_err(|error| failed("CoInitializeEx", &error))?;
    let program = HSTRING::from(program.as_os_str());
    let arguments = HSTRING::from(arguments.join(" "));
    // Not the folder of whoever started this run: programs load files from there.
    let folder = HSTRING::from(
        std::env::var_os("SystemRoot").unwrap_or_else(|| OsStr::new(r"C:\Windows").into()),
    );
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: the size is right, and the texts end with a zero and live until after the call.
    unsafe { ShellExecuteExW(&mut info) }.map_err(|error| failed("ShellExecuteExW", &error))?;
    let handle = info.hProcess;
    // SAFETY: the mask asks for this handle, which is ours to close. It is null if there is none.
    let process = (!handle.is_invalid()).then(|| unsafe { OwnedHandle::from_raw_handle(handle.0) });
    Ok(Elevated(process))
}

fn failed(call: &'static str, error: &Error) -> ElevateError {
    if error.code() == ERROR_CANCELLED.to_hresult() {
        return ElevateError::Cancelled;
    }
    ElevateError::Windows {
        call,
        code: error.code().0,
    }
}

/// Lets this process reach those of the system, as Task Manager does. Only for administrators.
///
/// Without it, services refuse even an administrator. Windows keeps protecting some processes.
///
/// # Errors
///
/// If this process has no administrator rights.
pub fn reach_system_processes() -> Result<(), ElevateError> {
    let mut token = HANDLE::default();
    let rights = TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY;
    // SAFETY: the pseudo handle is always valid and `token` is live.
    unsafe { OpenProcessToken(GetCurrentProcess(), rights, &mut token) }
        .map_err(|error| failed("OpenProcessToken", &error))?;
    // SAFETY: the handle was just opened here and has no other owner.
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let mut privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: LUID::default(),
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    let luid = &mut privileges.Privileges[0].Luid;
    // SAFETY: the name is a static text and `luid` is live.
    unsafe { LookupPrivilegeValueW(None, SE_DEBUG_NAME, luid) }
        .map_err(|error| failed("LookupPrivilegeValueW", &error))?;
    let handle = HANDLE(token.as_raw_handle());
    // SAFETY: `token` is open with the right to change privileges, and `privileges` holds as many
    // as it says.
    let result = unsafe {
        AdjustTokenPrivileges(handle, false, Some(&raw const privileges), 0, None, None)
            // Succeeds also when it changed nothing, and tells only this way.
            .and_then(|()| GetLastError().ok())
    };
    result.map_err(|error| failed("AdjustTokenPrivileges", &error))
}

/// Whether this process runs as an administrator already. `false` if Windows does not say.
#[must_use]
pub fn is_elevated() -> bool {
    crate::process::is_elevated().unwrap_or(false)
}

/// The process that started this one. It may have ended since.
#[must_use]
pub fn parent_id() -> Option<u32> {
    let mut information = PROCESS_BASIC_INFORMATION::default();
    let mut length = 0;
    // SAFETY: the pseudo handle is always valid, `information` is writable for the size given and
    // `length` is live.
    let status = unsafe {
        NtQueryInformationProcess(
            GetCurrentProcess(),
            ProcessBasicInformation,
            (&raw mut information).cast(),
            size_of::<PROCESS_BASIC_INFORMATION>() as u32,
            &mut length,
        )
    };
    let parent = u32::try_from(information.InheritedFromUniqueProcessId).ok();
    parent.filter(|_| status.is_ok())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

    use tm_collector::SystemSource;
    use tm_core::RawSample;
    use windows::Win32::System::Threading::PROCESS_SET_INFORMATION;

    use super::*;
    use crate::WindowsSource;
    use crate::process::Process;

    /// Only opens them. Fails before the privilege also as an administrator.
    #[test]
    fn administrator_reaches_services() {
        if !is_elevated() {
            assert!(reach_system_processes().is_err());
            return;
        }
        let mut sample = RawSample::default();
        WindowsSource::new().unwrap().sample(&mut sample).unwrap();
        let services = sample.processes.iter();
        let services = services.filter(|process| *process.name == *OsStr::new("svchost.exe"));
        let keys: Vec<_> = services.map(|process| process.key).collect();
        let open = |key: &&_| Process::open_for(**key, PROCESS_SET_INFORMATION).is_ok();
        let before = keys.iter().filter(open).count();
        reach_system_processes().unwrap();
        let after = keys.iter().filter(open).count();
        let all = keys.len();
        assert!(
            after > before || before == all,
            "{before}, then {after} of {all}"
        );
    }

    #[test]
    fn cancelled_prompt_is_not_an_error() {
        let cancelled = Error::from_hresult(ERROR_CANCELLED.to_hresult());
        let result = failed("ShellExecuteExW", &cancelled);
        assert_eq!(result, ElevateError::Cancelled);
        let other = Error::from_hresult(windows::Win32::Foundation::E_FAIL);
        assert!(matches!(
            failed("ShellExecuteExW", &other),
            ElevateError::Windows { .. }
        ));
    }

    #[test]
    fn parent_is_somebody_else() {
        let parent = parent_id();
        assert!(parent.is_some_and(|id| id != 0 && id != std::process::id()));
    }
}
