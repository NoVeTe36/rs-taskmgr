use std::ffi::OsStr;
use std::marker::PhantomData;

use tm_collector::ControlError;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    ILCreateFromPathW, ILFree, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    SHOpenFolderAndSelectItems, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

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

fn failed(call: &'static str) -> impl FnOnce(windows::core::Error) -> ControlError {
    move |error| ControlError::Windows {
        call,
        code: error.code().0,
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

/// Opens the page of Windows' settings about startup apps.
///
/// Can be slow, so do not call it on the UI thread. Call it on a thread without COM.
///
/// # Errors
///
/// If Windows does not open it.
pub fn open_startup_settings() -> Result<(), ControlError> {
    let _com = Com::start().map_err(failed("CoInitializeEx"))?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: w!("ms-settings:startupapps"),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: the size is right, and the address is a static text that ends with a zero.
    unsafe { ShellExecuteExW(&mut info) }.map_err(failed("ShellExecuteExW"))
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
