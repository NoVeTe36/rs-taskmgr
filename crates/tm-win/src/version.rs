use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;

/// The first Windows 11 that lets a program ask for Mica.
const FIRST_WITH_MICA: u32 = 22621;

/// Whether Windows can draw Mica behind a window.
#[must_use]
pub fn has_mica() -> bool {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..OSVERSIONINFOW::default()
    };
    // SAFETY: `version` is writable and says its size.
    let status = unsafe { RtlGetVersion(&mut version) };
    status.is_ok() && version.dwBuildNumber >= FIRST_WITH_MICA
}
