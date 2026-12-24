use std::ffi::OsStr;
use std::path::{Component, Path};

use tm_collector::{Icon, IconSource};
use windows::Win32::Foundation::{ERROR_SUCCESS, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::Storage::Packaging::Appx::{
    _PACKAGE_INFO_REFERENCE, ClosePackageInfo, GetPackageApplicationIds, OpenPackageInfoByFullName,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGetFileInfoW, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::{HSTRING, PCWSTR};

use crate::explorer::Com;

/// Pixels of a logo from a package. File icons come in the size that Windows calls large, which
/// is the same.
const SIZE_IN_PIXELS: i32 = 32;
/// Nothing asks for icons larger than this, so a larger bitmap is a mistake.
const LARGEST: i32 = 256;

/// Reads icons as Explorer does. Stays on the thread that made it.
pub struct WindowsIcons {
    _com: Com,
}

impl WindowsIcons {
    /// `None` if this thread cannot use COM.
    #[must_use]
    pub fn new() -> Option<Self> {
        Some(Self {
            _com: Com::start().ok()?,
        })
    }
}

impl IconSource for WindowsIcons {
    fn icon(&mut self, path: &OsStr) -> Option<Icon> {
        store_logo(path).or_else(|| file_icon(path))
    }
}

/// An icon that this program has to destroy.
struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: nobody else has the icon, and this is its last use. It fails only if the icon is
        // gone already.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// A bitmap that this program has to delete.
struct OwnedBitmap(HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        // SAFETY: nobody else has the bitmap, no device context has it selected, and this is its
        // last use. Deleting a null handle does nothing.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

fn file_icon(path: &OsStr) -> Option<Icon> {
    let path = HSTRING::from(path);
    let mut info = SHFILEINFOW::default();
    // SAFETY: `path` ends with a zero, and `info` is writable for the size given.
    let found = unsafe {
        SHGetFileInfoW(
            &path,
            FILE_FLAGS_AND_ATTRIBUTES::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if found == 0 || info.hIcon.is_invalid() {
        return None;
    }
    let icon = OwnedIcon(info.hIcon);

    let mut parts = ICONINFO::default();
    // SAFETY: `icon` is open and `parts` is live.
    unsafe { GetIconInfo(icon.0, &mut parts) }.ok()?;
    let (color, mask) = (OwnedBitmap(parts.hbmColor), OwnedBitmap(parts.hbmMask));
    if color.0.is_invalid() {
        // Black and white, from the days before Windows 95.
        return None;
    }
    let mut picture = pixels(&color)?;
    // An icon without transparency of its own has a second bitmap that says what to leave out.
    if alphas(&picture).all(|alpha| alpha == 0) {
        let mask = pixels(&mask)?;
        apply_mask(&mut picture, &mask);
    }
    Some(picture)
}

/// The logo of an app from Microsoft Store, whose program file usually has no icon.
fn store_logo(path: &OsStr) -> Option<Icon> {
    let app = application_id(package_name(Path::new(path))?)?;
    let name = HSTRING::from(format!(r"shell:AppsFolder\{app}"));
    // SAFETY: `name` ends with a zero and lives until after the call.
    let item: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&name, None) }.ok()?;
    let size = SIZE {
        cx: SIZE_IN_PIXELS,
        cy: SIZE_IN_PIXELS,
    };
    // SAFETY: takes no pointers. The bitmap is ours to delete.
    let bitmap = OwnedBitmap(unsafe { item.GetImage(size, SIIGBF_ICONONLY) }.ok()?);
    let mut picture = pixels(&bitmap)?;
    unmultiply(&mut picture);
    Some(picture)
}

/// The folder below `WindowsApps`, which has the full name of the package.
fn package_name(path: &Path) -> Option<&OsStr> {
    let mut parts = path.components().skip_while(
        |part| !matches!(part, Component::Normal(name) if name.eq_ignore_ascii_case("WindowsApps")),
    );
    parts.next()?;
    let package = parts.next()?.as_os_str();
    // The program is somewhere below that folder.
    parts.next().map(|_| package)
}

/// What Windows calls the first app of a package.
fn application_id(package: &OsStr) -> Option<String> {
    let package = HSTRING::from(package);
    let mut reference: *mut _PACKAGE_INFO_REFERENCE = std::ptr::null_mut();
    // SAFETY: `package` ends with a zero and `reference` is live.
    let opened = unsafe { OpenPackageInfoByFullName(&package, None, &mut reference) };
    if opened != ERROR_SUCCESS {
        return None;
    }
    let mut length = 0;
    // SAFETY: `reference` is open. Without a buffer, the call only writes the length that it needs.
    let _ = unsafe { GetPackageApplicationIds(reference, &mut length, None, None) };
    // Pointers to texts, which follow in the same buffer.
    let mut buffer = vec![0u64; (length as usize).div_ceil(size_of::<u64>())];
    let mut count = 0;
    let bytes = buffer.as_mut_ptr().cast();
    // SAFETY: `reference` is open, `buffer` is writable for `length` bytes and `count` is live.
    let read =
        unsafe { GetPackageApplicationIds(reference, &mut length, Some(bytes), Some(&mut count)) };
    // SAFETY: opened above, and this is its last use.
    let _ = unsafe { ClosePackageInfo(reference) };
    let first = *buffer.first()?;
    if read != ERROR_SUCCESS || count == 0 || first == 0 {
        return None;
    }
    let text = PCWSTR(std::ptr::with_exposed_provenance(first as usize));
    // SAFETY: the call succeeded, so the first entry points to a text in `buffer` that ends with a
    // zero, and `buffer` is still there.
    unsafe { text.to_string() }.ok()
}

/// The pixels of a square bitmap, from the top.
fn pixels(bitmap: &OwnedBitmap) -> Option<Icon> {
    let mut about = BITMAP::default();
    let size = size_of::<BITMAP>() as i32;
    // SAFETY: the bitmap is open and `about` is writable for `size` bytes.
    let read = unsafe { GetObjectW(bitmap.0.into(), size, Some((&raw mut about).cast())) };
    let side = about.bmWidth;
    if read == 0 || side != about.bmHeight || !(1..=LARGEST).contains(&side) {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            // Negative: the first row is the top one.
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let rows = side.unsigned_abs();
    let mut bgra = vec![0u8; (rows * rows * 4) as usize];
    // SAFETY: takes no pointers. The context of the whole screen is given back below.
    let screen = unsafe { GetDC(None) };
    // SAFETY: the bitmap is open and in no device context. 32 bits a pixel need no padding, so
    // `bgra` has room for exactly the rows asked for, and `info` describes it.
    let copied = unsafe {
        GetDIBits(
            screen,
            bitmap.0,
            0,
            rows,
            Some(bgra.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    // SAFETY: from `GetDC` above, on this same thread.
    unsafe { ReleaseDC(None, screen) };
    (copied == side).then_some(Icon { size: rows, bgra })
}

fn alphas(icon: &Icon) -> impl Iterator<Item = u8> {
    let (pixels, _) = icon.bgra.as_chunks::<4>();
    pixels.iter().map(|&[.., alpha]| alpha)
}

/// Shows the pixels that are black in `mask`.
fn apply_mask(icon: &mut Icon, mask: &Icon) {
    let (pixels, _) = icon.bgra.as_chunks_mut::<4>();
    let (mask, _) = mask.bgra.as_chunks::<4>();
    for (pixel, mask) in pixels.iter_mut().zip(mask) {
        pixel[3] = if mask[0] == 0 { u8::MAX } else { 0 };
    }
}

/// Undoes the multiplication of the colors by the alpha.
fn unmultiply(icon: &mut Icon) {
    let (pixels, _) = icon.bgra.as_chunks_mut::<4>();
    for [blue, green, red, alpha] in pixels {
        let alpha = u16::from(*alpha);
        if alpha == 0 {
            continue;
        }
        for color in [blue, green, red] {
            let full = (u16::from(*color) * 255 + alpha / 2) / alpha;
            *color = u8::try_from(full).unwrap_or(u8::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

    use super::*;

    fn one_pixel(bgra: [u8; 4]) -> Icon {
        Icon {
            size: 1,
            bgra: bgra.into(),
        }
    }

    #[test]
    fn package_is_the_folder_below_windows_apps() {
        for (path, package) in [
            (
                r"C:\Program Files\WindowsApps\A.B_1.0_x64__xyz\app\a.exe",
                Some("A.B_1.0_x64__xyz"),
            ),
            (r"D:\windowsapps\P_1\a.exe", Some("P_1")),
            (
                r"C:\Users\x\AppData\Local\Microsoft\WindowsApps\a.exe",
                None,
            ),
            (r"C:\Windows\explorer.exe", None),
        ] {
            let found = package_name(Path::new(path));
            assert_eq!(found, package.map(OsStr::new), "{path}");
        }
    }

    #[test]
    fn colors_are_undone() {
        let mut icon = one_pixel([64, 128, 0, 128]);
        unmultiply(&mut icon);
        assert_eq!(icon.bgra, [128, 255, 0, 128]);
        let mut clear = one_pixel([0, 0, 0, 0]);
        unmultiply(&mut clear);
        assert_eq!(clear.bgra, [0, 0, 0, 0]);
    }

    #[test]
    fn mask_decides_what_shows() {
        for (mask, alpha) in [(0, 255), (255, 0)] {
            let mut icon = one_pixel([1, 2, 3, 0]);
            apply_mask(&mut icon, &one_pixel([mask, mask, mask, 0]));
            assert_eq!(icon.bgra, [1, 2, 3, alpha]);
        }
    }

    #[test]
    fn missing_file_has_no_icon() {
        let mut icons = WindowsIcons::new().unwrap();
        assert_eq!(icons.icon(OsStr::new(r"C:\no such folder\no.exe")), None);
    }
}
