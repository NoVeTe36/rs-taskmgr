#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

use std::ffi::OsStr;
use std::sync::Mutex;

use tm_collector::IconSource;
use tm_win::WindowsIcons;
use windows::Win32::System::Threading::{
    GET_GUI_RESOURCES_FLAGS, GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
};

const PROGRAM: &str = env!("CARGO_BIN_EXE_rs-taskmgr");

/// Held while reading icons. The program does that on one thread only, and with two at once,
/// Windows sometimes gives no icon.
static ONE_READER: Mutex<()> = Mutex::new(());

#[test]
fn own_icon_has_pixels() {
    let _reader = ONE_READER.lock().unwrap();
    let icon = WindowsIcons::new().unwrap().icon(OsStr::new(PROGRAM));
    let icon = icon.unwrap();
    assert_eq!(icon.size, 32);
    assert_eq!(icon.bgra.len(), 32 * 32 * 4);
    let (pixels, _) = icon.bgra.as_chunks::<4>();
    assert!(pixels.iter().any(|pixel| pixel[3] > 0), "nothing to see");
    assert!(pixels.iter().any(|pixel| pixel[..3] != pixels[0][..3]));
}

fn objects(kind: GET_GUI_RESOURCES_FLAGS) -> u32 {
    // SAFETY: the pseudo handle is always valid.
    unsafe { GetGuiResources(GetCurrentProcess(), kind) }
}

#[test]
fn reading_icons_leaks_nothing() {
    let _reader = ONE_READER.lock().unwrap();
    let mut icons = WindowsIcons::new().unwrap();
    let count = || [GR_GDIOBJECTS, GR_USEROBJECTS].map(objects);
    for _ in 0..10 {
        icons.icon(OsStr::new(PROGRAM)).unwrap();
    }
    let before = count();
    for _ in 0..1000 {
        icons.icon(OsStr::new(PROGRAM)).unwrap();
    }
    let after = count();
    // Other threads of Windows may add a few of their own.
    let is_same = before
        .iter()
        .zip(after)
        .all(|(&before, after)| after <= before + 5);
    assert!(is_same, "{before:?} objects became {after:?}");
}
