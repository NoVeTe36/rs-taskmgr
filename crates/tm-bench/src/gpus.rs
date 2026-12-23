//! How long each graphics adapter takes to start. GPUI takes the first one that works, before it opens
//! a window.

use std::fmt::Write;
use std::time::Instant;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, IDXGIFactory1};

/// A line for each adapter, in the order in which Windows lists them.
///
/// # Errors
///
/// If Windows cannot list the adapters. One that does not start is told in its line.
pub fn report() -> windows::core::Result<String> {
    let mut text = String::new();
    let started = Instant::now();
    // SAFETY: takes no pointers from us.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
    let _ = writeln!(text, "factory: {} ms", started.elapsed().as_millis());
    for index in 0.. {
        // SAFETY: `factory` is a live interface.
        let adapter = match unsafe { factory.EnumAdapters1(index) } {
            Ok(adapter) => adapter,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(error),
        };
        // SAFETY: `adapter` is a live interface.
        let name = unsafe { adapter.GetDesc1() }?.Description;
        let name = String::from_utf16_lossy(&name);
        let name = name.trim_end_matches('\0');
        for attempt in ["first", "again"] {
            let mut device = None;
            let started = Instant::now();
            // SAFETY: `adapter` is live, `device` is a live place for the result, and the others are
            // left out. With an adapter given, the driver type has to be UNKNOWN.
            let created = unsafe {
                D3D11CreateDevice(
                    &adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                )
            };
            let time = started.elapsed().as_millis();
            let _ = match created {
                Ok(()) => writeln!(text, "{index} {name}: {attempt} {time} ms"),
                Err(error) => writeln!(text, "{index} {name}: {attempt} {time} ms, {error}"),
            };
        }
    }
    Ok(text)
}
