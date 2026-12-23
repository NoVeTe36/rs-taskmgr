use std::ffi::OsString;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use tm_collector::{Details, DetailsError, ProcessDetails};
use tm_core::ProcessKey;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, HANDLE, STATUS_ACCESS_DENIED, STATUS_NOT_FOUND,
    STATUS_PROCESS_IS_TERMINATING,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process, OpenProcessToken};
use windows::core::BOOL;

use crate::process::{OpenError, Process, os_string};

/// A `UNICODE_STRING`, then at most 64 KB of text with its terminator.
const COMMAND_LINE_BYTES: usize = 16 + 64 * 1024 + 8;

/// Reads the details of one process from Windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsDetails;

impl ProcessDetails for WindowsDetails {
    fn details(&self, key: ProcessKey) -> Result<Details, DetailsError> {
        if key.pid == 0 {
            // The time that processors were idle. There is nothing to open.
            return Err(DetailsError::Protected);
        }
        let process = Process::open(key).map_err(|error| match error {
            OpenError::Gone => DetailsError::Gone,
            OpenError::Windows { call, source } => {
                if source.code() == ERROR_ACCESS_DENIED.to_hresult() {
                    denied()
                } else {
                    failed(call)(source)
                }
            }
        })?;
        Ok(Details {
            command_line: command_line(&process)?,
            is_32_bit: is_32_bit(&process).map_err(failed("IsWow64Process"))?,
        })
    }
}

fn failed(call: &'static str) -> impl FnOnce(windows::core::Error) -> DetailsError {
    move |source| DetailsError::Windows {
        call,
        code: source.code().0,
    }
}

/// Why Windows said no: being an administrator would help, unless this already runs as one.
fn denied() -> DetailsError {
    if is_elevated().unwrap_or(false) {
        DetailsError::Protected
    } else {
        DetailsError::NeedsAdministrator
    }
}

/// Windows copies the command line into our buffer: nothing here reads the other process's memory.
fn command_line(process: &Process) -> Result<OsString, DetailsError> {
    let mut buffer = vec![0u64; COMMAND_LINE_BYTES / size_of::<u64>()];
    let size = size_of_val(buffer.as_slice()) as u32;
    let base = buffer.as_mut_ptr();
    let mut length = 0;
    // SAFETY: the handle is open, `buffer` is writable for `size` bytes and `length` is live.
    let status = unsafe {
        NtQueryInformationProcess(
            process.handle(),
            ProcessCommandLineInformation,
            base.cast(),
            size,
            &mut length,
        )
    };
    match status {
        // Processes without a program file, such as Registry, have no command line.
        STATUS_NOT_FOUND => return Ok(OsString::new()),
        STATUS_PROCESS_IS_TERMINATING => return Err(DetailsError::Gone),
        STATUS_ACCESS_DENIED => return Err(denied()),
        status if status.is_err() => {
            return Err(DetailsError::Windows {
                call: "NtQueryInformationProcess",
                code: status.0,
            });
        }
        _ => {}
    }
    let bytes: Vec<u8> = buffer.iter().flat_map(|word| word.to_le_bytes()).collect();
    let text = unicode_string(&bytes, base.addr()).ok_or(DetailsError::Windows {
        call: "NtQueryInformationProcess",
        code: 0,
    })?;
    Ok(os_string(text))
}

/// The text of the `UNICODE_STRING` at the start of `bytes`, which were filled at address `base`.
fn unicode_string(bytes: &[u8], base: usize) -> Option<&[u8]> {
    let length = usize::from(u16::from_le_bytes(*bytes.first_chunk()?));
    if length == 0 {
        return Some(&[]);
    }
    let pointer = usize::from_le_bytes(*bytes.get(8..)?.first_chunk()?);
    let start = pointer.checked_sub(base)?;
    bytes.get(start..start.checked_add(length)?)
}

fn is_32_bit(process: &Process) -> windows::core::Result<bool> {
    let mut is_wow64 = BOOL::default();
    // SAFETY: the handle is open and `is_wow64` is live.
    unsafe { IsWow64Process(process.handle(), &mut is_wow64) }?;
    Ok(is_wow64.as_bool())
}

fn is_elevated() -> windows::core::Result<bool> {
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
