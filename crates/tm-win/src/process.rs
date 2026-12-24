//! Opens one process, and makes sure that it is the right one.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use tm_core::ProcessKey;
use windows::Win32::Foundation::{ERROR_INVALID_PARAMETER, FILETIME, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_ACCESS_RIGHTS,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

/// The longest path Windows can return, in UTF-16 units.
const MAX_PATH_LENGTH: usize = 32 * 1024;

pub(crate) enum OpenError {
    Gone,
    Windows {
        call: &'static str,
        source: windows::core::Error,
    },
}

/// A process open for reading what any user may read, or for more if asked. Its id is not reused while this lives.
pub(crate) struct Process(OwnedHandle);

impl Process {
    /// Fails with [`OpenError::Gone`] if the process id now belongs to another process.
    pub(crate) fn open(key: ProcessKey) -> Result<Self, OpenError> {
        Self::open_for(key, PROCESS_ACCESS_RIGHTS::default())
    }

    /// Like [`open`](Self::open), also allowed to do what `extra` says.
    pub(crate) fn open_for(
        key: ProcessKey,
        extra: PROCESS_ACCESS_RIGHTS,
    ) -> Result<Self, OpenError> {
        let rights = PROCESS_QUERY_LIMITED_INFORMATION | extra;
        // SAFETY: takes no pointers.
        let handle = unsafe { OpenProcess(rights, false, key.pid) }.map_err(|source| {
            if source.code() == ERROR_INVALID_PARAMETER.to_hresult() {
                return OpenError::Gone;
            }
            OpenError::Windows {
                call: "OpenProcess",
                source,
            }
        })?;
        // SAFETY: the handle was just opened here and has no other owner.
        let process = Self(unsafe { OwnedHandle::from_raw_handle(handle.0) });
        let created = created(process.handle()).map_err(|source| OpenError::Windows {
            call: "GetProcessTimes",
            source,
        })?;
        if created == key.created {
            Ok(process)
        } else {
            Err(OpenError::Gone)
        }
    }

    pub(crate) fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    pub(crate) fn image_path(&self) -> windows::core::Result<OsString> {
        let mut path = vec![0u16; MAX_PATH_LENGTH];
        let mut length = MAX_PATH_LENGTH as u32;
        // SAFETY: the handle is open, `path` is writable for `length` units and `length` is live.
        unsafe {
            QueryFullProcessImageNameW(
                self.handle(),
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            )
        }?;
        path.truncate(length as usize);
        Ok(OsString::from_wide(&path))
    }
}

/// When the process started, in the units of [`ProcessKey::created`].
fn created(process: HANDLE) -> windows::core::Result<u64> {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: the caller's handle is open and the four pointers are distinct, live FILETIMEs.
    unsafe { GetProcessTimes(process, created, exited, kernel, user) }?;
    Ok(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

/// Creation time and private bytes of this process, from documented calls.
pub(crate) fn this_process() -> windows::core::Result<(ProcessKey, u64)> {
    // SAFETY: takes nothing; the pseudo handle it returns is always valid and needs no closing.
    let process = unsafe { GetCurrentProcess() };
    let key = ProcessKey {
        pid: std::process::id(),
        created: created(process)?,
    };
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&counters) as u32;
    let pointer: *mut PROCESS_MEMORY_COUNTERS = (&raw mut counters).cast();
    // SAFETY: the pseudo handle is valid and `counters` is writable for `size` bytes, which tells
    // the call which of its layouts this is.
    unsafe { GetProcessMemoryInfo(process, pointer, size) }?;
    Ok((key, counters.PrivateUsage as u64))
}

/// Whether this process runs with administrator rights.
pub(crate) fn is_elevated() -> windows::core::Result<bool> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle is always valid and `token` is live.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
    // SAFETY: the handle was just opened here and has no other owner.
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    // SAFETY: `token` is open, `elevation` is writable for the size given and `length` is live.
    unsafe {
        GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        )
    }?;
    Ok(elevation.TokenIsElevated != 0)
}

/// UTF-16 in little-endian bytes, as the parser returns it.
pub(crate) fn os_string(utf16: &[u8]) -> OsString {
    let (units, _) = utf16.as_chunks();
    let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    OsString::from_wide(&units)
}

/// Windows gives process 0 no name.
pub(crate) fn idle_name() -> &'static OsStr {
    OsStr::new("System Idle Process")
}
