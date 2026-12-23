//! Processors, memory, disks and network of the whole computer.

use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

use tm_core::{Memory, RawAdapter, RawCore, RawDisk, RawSystem};
use windows::Wdk::System::SystemInformation::SystemProcessorPerformanceInformation;
use windows::Win32::Foundation::{HANDLE, NTSTATUS};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::Threading::GetActiveProcessorGroupCount;
use windows::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION;
use windows::core::HSTRING;

/// How often to look for disks that were plugged in.
const DISK_SEARCH_INTERVAL: Duration = Duration::from_secs(10);
/// Disk numbers can have gaps, so every one below this is tried.
const MAX_DISKS: u32 = 32;
/// The most logical processors a processor group can have.
const GROUP_SIZE: usize = 64;

// Bits of MIB_IF_ROW2::InterfaceAndOperStatusFlags.
const HARDWARE_INTERFACE: u8 = 1 << 0;
const FILTER_INTERFACE: u8 = 1 << 1;

#[derive(Debug, Default)]
pub(crate) struct SystemReader {
    disk_ids: Vec<u32>,
    disks_searched: Option<Instant>,
}

impl SystemReader {
    /// Overwrites `out`. A part that Windows does not give is left empty; the others still work.
    pub(crate) fn read(&mut self, out: &mut RawSystem) {
        read_cores(&mut out.cores);
        out.memory = memory().ok();
        out.disks = self.disks();
        out.adapters = adapters().ok();
    }

    fn disks(&mut self) -> Option<Vec<RawDisk>> {
        if self
            .disks_searched
            .is_none_or(|at| at.elapsed() >= DISK_SEARCH_INTERVAL)
        {
            self.disks_searched = Some(Instant::now());
            self.disk_ids.clear();
            self.disk_ids.extend(0..MAX_DISKS);
        }
        let mut disks = Vec::new();
        // One that fails was unplugged, or never there. It is tried again at the next search.
        self.disk_ids.retain(|&id| match disk(id) {
            Ok(disk) => {
                disks.push(disk);
                true
            }
            Err(_) => false,
        });
        (!disks.is_empty()).then_some(disks)
    }
}

/// Leaves `cores` empty if any processor group cannot be read: a partial total would be wrong.
fn read_cores(cores: &mut Vec<RawCore>) {
    cores.clear();
    // SAFETY: takes nothing.
    let groups = unsafe { GetActiveProcessorGroupCount() };
    for group in 0..groups {
        let mut times = [SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION::default(); GROUP_SIZE];
        let mut length = 0;
        // SAFETY: the input is a live u16, which is what this information class takes, `times` is
        // writable for the size given, and `length` is live.
        let status = unsafe {
            NtQuerySystemInformationEx(
                SystemProcessorPerformanceInformation.0,
                (&raw const group).cast(),
                size_of_val(&group) as u32,
                times.as_mut_ptr().cast(),
                size_of_val(&times) as u32,
                &mut length,
            )
        };
        if status.is_err() {
            cores.clear();
            return;
        }
        let count = length as usize / size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>();
        cores.extend(times.iter().take(count).map(|core| RawCore {
            idle: core.IdleTime.cast_unsigned(),
            kernel: core.KernelTime.cast_unsigned(),
            user: core.UserTime.cast_unsigned(),
        }));
    }
}

// Missing from the `windows` crate. `NtQuerySystemInformation` sees only one processor group.
windows::core::link!("ntdll.dll" "system" fn NtQuerySystemInformationEx(
    class: i32,
    input: *const c_void,
    input_length: u32,
    output: *mut c_void,
    output_length: u32,
    returned_length: *mut u32
) -> NTSTATUS);

fn memory() -> windows::core::Result<Memory> {
    let mut info = PERFORMANCE_INFORMATION::default();
    let size = size_of_val(&info) as u32;
    // SAFETY: `info` is writable for `size` bytes.
    unsafe { GetPerformanceInfo(&mut info, size) }?;
    let bytes = |pages: usize| (pages as u64).saturating_mul(info.PageSize as u64);
    Ok(Memory {
        total: bytes(info.PhysicalTotal),
        available: bytes(info.PhysicalAvailable),
        commit_used: bytes(info.CommitTotal),
        commit_limit: bytes(info.CommitLimit),
    })
}

/// Opens the disk only for the call: a handle kept open would stop the user from ejecting a USB
/// drive.
fn disk(id: u32) -> windows::core::Result<RawDisk> {
    let path = HSTRING::from(format!(r"\\.\PhysicalDrive{id}"));
    // SAFETY: `path` is a live, NUL-terminated string. Access 0 is enough to read the counters,
    // and needs no administrator rights.
    let handle = unsafe {
        CreateFileW(
            &path,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }?;
    // SAFETY: the handle was just opened here and has no other owner.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle.0) };

    let mut counters = DISK_PERFORMANCE::default();
    let mut length = 0;
    // SAFETY: the handle is open, `counters` is writable for the size given and `length` is live.
    unsafe {
        DeviceIoControl(
            HANDLE(handle.as_raw_handle()),
            IOCTL_DISK_PERFORMANCE,
            None,
            0,
            Some((&raw mut counters).cast()),
            size_of::<DISK_PERFORMANCE>() as u32,
            Some(&mut length),
            None,
        )
    }?;
    Ok(RawDisk {
        id,
        read_bytes: counters.BytesRead.cast_unsigned(),
        write_bytes: counters.BytesWritten.cast_unsigned(),
        idle: counters.IdleTime.cast_unsigned(),
        clock: counters.QueryTime.cast_unsigned(),
    })
}

/// The adapters that are real devices and connected. Filters and virtual adapters count the same
/// traffic again.
fn adapters() -> windows::core::Result<Vec<RawAdapter>> {
    let is_counted = |row: &&MIB_IF_ROW2| {
        let flags = row.InterfaceAndOperStatusFlags._bitfield;
        flags & HARDWARE_INTERFACE != 0
            && flags & FILTER_INTERFACE == 0
            && row.OperStatus == IfOperStatusUp
    };
    let table = AdapterTable::read()?;
    Ok(table
        .rows()
        .iter()
        .filter(is_counted)
        .map(|row| RawAdapter {
            // SAFETY: both views of this union cover the same 64 bits, and any bits are a u64.
            luid: unsafe { row.InterfaceLuid.Value },
            received: row.InOctets,
            sent: row.OutOctets,
        })
        .collect())
}

/// A table that Windows allocated. Never null.
struct AdapterTable(*mut MIB_IF_TABLE2);

impl AdapterTable {
    fn read() -> windows::core::Result<Self> {
        let mut table = std::ptr::null_mut();
        // SAFETY: `table` is a live out pointer, set when the call succeeds.
        unsafe { GetIfTable2(&mut table) }.ok()?;
        Ok(Self(table))
    }

    fn rows(&self) -> &[MIB_IF_ROW2] {
        // SAFETY: the table lives as long as `self`, and `NumEntries` rows start at `Table`. The
        // pointer is not made from a reference to `Table`, which would cover only one row.
        unsafe {
            let count = (*self.0).NumEntries as usize;
            std::slice::from_raw_parts((&raw const (*self.0).Table).cast(), count)
        }
    }
}

impl Drop for AdapterTable {
    fn drop(&mut self) {
        // SAFETY: the table came from GetIfTable2 and is freed only here.
        unsafe { FreeMibTable(self.0.cast()) };
    }
}
