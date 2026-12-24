use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
use windows::core::{HSTRING, Interface, Result};

/// Longer than any path that Windows puts into a shortcut.
const LONGEST: usize = 1024;

/// What a shortcut points to, as it is written there. Empty if that is not a file.
///
/// Does not look for the target, which can take long and even change the shortcut. The thread
/// needs COM.
pub(crate) fn target(shortcut: &Path) -> Result<OsString> {
    // SAFETY: the class has this interface, and lives as long as the pointer that comes back.
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    let file: IPersistFile = link.cast()?;
    let shortcut = HSTRING::from(shortcut);
    // SAFETY: `shortcut` ends with a zero and lives until after the call.
    unsafe { file.Load(&shortcut, STGM_READ) }?;
    let mut target = [0; LONGEST];
    // SAFETY: `target` is writable as a whole. Nothing is asked about the file.
    unsafe { link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) }?;
    let end = target.iter().position(|&unit| unit == 0);
    Ok(OsString::from_wide(&target[..end.unwrap_or(LONGEST)]))
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

    use super::*;

    /// Makes a shortcut. The thread needs COM.
    pub(crate) fn make(shortcut: &Path, target: &str) {
        // SAFETY: as in `target`, and both texts end with a zero and live until after the calls.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(target)).unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(&HSTRING::from(shortcut), true).unwrap();
        }
    }
}
