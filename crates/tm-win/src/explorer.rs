use std::ffi::OsStr;
use std::marker::PhantomData;

use tm_collector::ControlError;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
use windows::core::HSTRING;

/// COM on this thread, for as long as this lives. Holds a raw pointer type so that it stays there.
pub(crate) struct Com(PhantomData<*const ()>);

impl Com {
    pub(crate) fn start() -> windows::core::Result<Self> {
        // SAFETY: takes no pointers. Dropping `Com` undoes it on the same thread, because `Com`
        // cannot be sent to another one.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: matches the call in `start`, which succeeded.
        unsafe { CoUninitialize() };
    }
}

/// Opens the folder of a file in Explorer, with the file selected. Runs nothing.
///
/// Can be slow, so do not call it on the UI thread. Call it on a thread without COM.
///
/// # Errors
///
/// If the file is not there any more, or Explorer does not answer.
pub fn show_in_folder(path: &OsStr) -> Result<(), ControlError> {
    let failed = |call| {
        move |error: windows::core::Error| ControlError::Windows {
            call,
            code: error.code().0,
        }
    };
    let _com = Com::start().map_err(failed("CoInitializeEx"))?;
    let path = HSTRING::from(path);
    // SAFETY: `path` ends with a zero and lives until after the call.
    let item = unsafe { ILCreateFromPathW(&path) };
    if item.is_null() {
        return Err(failed("ILCreateFromPathW")(
            windows::core::Error::from_thread(),
        ));
    }
    // SAFETY: `item` is a whole item list. Without children it is itself what to select.
    let shown = unsafe { SHOpenFolderAndSelectItems(item, None, 0) };
    // SAFETY: made by `ILCreateFromPathW`, and nobody uses it any more.
    unsafe { ILFree(Some(item)) };
    shown.map_err(failed("SHOpenFolderAndSelectItems"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Does not open a window: there is no such file.
    #[test]
    fn missing_file_is_an_error() {
        let result = show_in_folder(OsStr::new(r"C:\no such folder\no such file.exe"));
        assert!(matches!(result, Err(ControlError::Windows { .. })));
    }
}
