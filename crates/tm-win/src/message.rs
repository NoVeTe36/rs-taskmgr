use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::HSTRING;

/// Shows an error in a box of its own, for when the application has no window to show it in.
/// Returns once the user closes it.
pub fn show_error(title: &str, text: &str) {
    let (title, text) = (HSTRING::from(title), HSTRING::from(text));
    // SAFETY: both strings end with a NUL and outlive the call. There is no owner window.
    unsafe { MessageBoxW(None, &text, &title, MB_OK | MB_ICONERROR) };
}
