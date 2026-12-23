//! Windows must be able to tell which application this is, and must not run it elevated.
#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

use std::collections::HashMap;
use std::ffi::c_void;

use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::core::{HSTRING, PCWSTR};

/// US English, Unicode: the one string table `app.rc` declares.
const STRING_TABLE: &str = "040904B0";

fn read_version_info(exe: &str) -> HashMap<&'static str, String> {
    let path = HSTRING::from(exe);
    // SAFETY: `path` is a NUL-terminated wide string that outlives the call.
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    assert_ne!(size, 0, "{exe} has no version information");

    let mut block = vec![0_u8; size as usize];
    // SAFETY: `block` is writable for exactly the `size` bytes passed.
    unsafe { GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()) }.unwrap();

    [
        "ProductName",
        "CompanyName",
        "FileVersion",
        "FileDescription",
    ]
    .into_iter()
    .map(|name| (name, query_string(&block, name)))
    .collect()
}

fn query_string(block: &[u8], name: &str) -> String {
    let key = HSTRING::from(format!("\\StringFileInfo\\{STRING_TABLE}\\{name}"));
    let mut value: *mut c_void = std::ptr::null_mut();
    let mut length = 0_u32;
    // SAFETY: `block` holds a version resource filled by GetFileVersionInfoW and outlives
    // every use of `value`, which points into it.
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            PCWSTR(key.as_ptr()),
            &mut value,
            &mut length,
        )
    };
    assert!(found.as_bool() && length > 0, "{name} is missing");
    // SAFETY: on success `value` points to a NUL-terminated wide string inside `block`.
    unsafe { PCWSTR(value.cast()).to_string() }.unwrap()
}

#[test]
fn exe_carries_identity() {
    let info = read_version_info(env!("CARGO_BIN_EXE_rs-taskmgr"));
    assert_eq!(info["ProductName"], "rs-taskmgr");
    assert_eq!(info["CompanyName"], "Nguyen Viet Tung");
    assert_eq!(info["FileVersion"], env!("CARGO_PKG_VERSION"));
    assert_eq!(info["FileDescription"], "rs-taskmgr task manager");
}

#[test]
fn exe_runs_without_elevation() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_rs-taskmgr")).unwrap();
    let wanted = br#"level="asInvoker""#;
    assert!(
        exe.windows(wanted.len()).any(|window| window == wanted),
        "the embedded manifest does not ask for asInvoker"
    );
}

#[test]
fn exe_has_one_manifest_that_knows_about_scaling() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_rs-taskmgr")).unwrap();
    let count = |wanted: &[u8]| {
        exe.windows(wanted.len())
            .filter(|window| *window == wanted)
            .count()
    };
    assert_eq!(count(b"manifestVersion="), 1);
    assert_eq!(count(b">PerMonitorV2<"), 1);
}
