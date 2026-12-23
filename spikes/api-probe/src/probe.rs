use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fmt::Write;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{HANDLE, NTSTATUS, STATUS_INFO_LENGTH_MISMATCH};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE};
use windows::Win32::System::Performance::{
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{HSTRING, PWSTR, w};

const ROUNDS: usize = 100;
/// Highest `PhysicalDriveN` tried. Numbers can have gaps, so every one is tried.
const MAX_DRIVES: u32 = 32;

// Offsets in the x64 SYSTEM_PROCESS_INFORMATION.
const NEXT_ENTRY: usize = 0;
const PROCESS_ID: usize = 80;
const PRIVATE_PAGE_COUNT: usize = 200;

pub fn run() -> Result<String> {
    let mut json = String::from("{\n");

    let mut buffer = vec![0u64; 64 * 1024];
    let times = time(|| read_processes(&mut buffer).map(drop))?;
    let length = read_processes(&mut buffer)?;
    let processes = parse(&buffer, length)?;
    let own_id = u64::from(std::process::id());
    let own_count = processes
        .iter()
        .find(|process| process.id == own_id)
        .context("this process is not in the list")?
        .private_page_count;
    write!(
        json,
        "  \"processes\": {{ {times}, \"count\": {}, \"bytes\": {length} }},\n  \
         \"private_bytes\": {{ \"private_page_count\": {own_count}, \"private_usage\": {} }},\n",
        processes.len(),
        private_usage()?,
    )?;

    disks(&mut json)?;
    pdh(&mut json)?;

    let mut rows = 0;
    let times = time(|| {
        rows = count_interfaces()?;
        Ok(())
    })?;
    writeln!(
        json,
        "  \"get_if_table2\": {{ {times}, \"rows\": {rows} }},"
    )?;

    let (mut opened, mut paths, mut lines) = (Tally::default(), Tally::default(), Tally::default());
    for process in &processes {
        // Process 0 is the idle time, not a process.
        if process.id != 0 {
            details(process.id as u32, &mut opened, &mut paths, &mut lines);
        }
    }
    write!(
        json,
        "  \"open_process\": {},\n  \"image_path\": {},\n  \"command_line\": {}\n}}\n",
        opened.json(),
        paths.json(),
        lines.json()
    )?;
    Ok(json)
}

/// Runs `call` `ROUNDS` times and gives its p50 and p99 as JSON fields.
fn time(mut call: impl FnMut() -> Result<()>) -> Result<String> {
    let mut times = Vec::with_capacity(ROUNDS);
    for _ in 0..ROUNDS {
        let start = Instant::now();
        call()?;
        times.push(start.elapsed());
    }
    times.sort();
    let ms = |percent: usize| times[(ROUNDS * percent).div_ceil(100) - 1].as_secs_f64() * 1000.0;
    Ok(format!(
        "\"p50_ms\": {:.3}, \"p99_ms\": {:.3}",
        ms(50),
        ms(99)
    ))
}

/// Successes, and how often each error code came up.
#[derive(Default)]
struct Tally {
    ok: u32,
    errors: BTreeMap<u32, u32>,
}

impl Tally {
    fn add<T>(&mut self, result: windows::core::Result<T>) -> Option<T> {
        match result {
            Ok(value) => {
                self.ok += 1;
                Some(value)
            }
            Err(error) => {
                *self.errors.entry(error.code().0 as u32).or_default() += 1;
                None
            }
        }
    }

    fn json(&self) -> String {
        let errors: Vec<_> = self
            .errors
            .iter()
            .map(|(code, count)| format!("\"0x{code:08X}\": {count}"))
            .collect();
        format!(
            "{{ \"ok\": {}, \"errors\": {{ {} }} }}",
            self.ok,
            errors.join(", ")
        )
    }
}

struct ProcessEntry {
    id: u64,
    private_page_count: u64,
}

/// Fills `buffer`, growing it as needed, and returns the number of bytes used.
fn read_processes(buffer: &mut Vec<u64>) -> Result<usize> {
    loop {
        let size = (buffer.len() * 8) as u32;
        let mut length = 0;
        // SAFETY: `buffer` is writable for `size` bytes and 8-byte aligned; `length` is live.
        let status = unsafe {
            NtQuerySystemInformation(
                SystemProcessInformation,
                buffer.as_mut_ptr().cast(),
                size,
                &mut length,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            // Room to spare: processes can start before the next call.
            buffer.resize(length as usize / 8 + 8 * 1024, 0);
            continue;
        }
        status.ok().context("NtQuerySystemInformation")?;
        return Ok(length as usize);
    }
}

fn parse(buffer: &[u64], length: usize) -> Result<Vec<ProcessEntry>> {
    let bytes: Vec<u8> = buffer.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let bytes = &bytes[..length.min(bytes.len())];
    let read = |offset: usize| {
        bytes
            .get(offset..)
            .and_then(|rest| rest.first_chunk())
            .map(|chunk| u64::from_ne_bytes(*chunk))
            .context("a process entry runs past the buffer")
    };
    let mut entries = Vec::new();
    let mut base = 0;
    loop {
        entries.push(ProcessEntry {
            id: read(base + PROCESS_ID)?,
            private_page_count: read(base + PRIVATE_PAGE_COUNT)?,
        });
        // The low half is NextEntryOffset, the high half NumberOfThreads.
        match read(base + NEXT_ENTRY)? as u32 {
            0 => return Ok(entries),
            next => base += next as usize,
        }
    }
}

fn private_usage() -> Result<usize> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&counters) as u32;
    let pointer: *mut PROCESS_MEMORY_COUNTERS = (&raw mut counters).cast();
    // SAFETY: the pseudo handle is always valid; `counters` is writable for `size` bytes.
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), pointer, size) }
        .context("GetProcessMemoryInfo")?;
    Ok(counters.PrivateUsage)
}

fn disks(json: &mut String) -> Result<()> {
    let (mut opened, mut read) = (Tally::default(), Tally::default());
    let mut handles = Vec::new();
    for number in 0..MAX_DRIVES {
        if let Some(handle) = opened.add(open_drive(number)) {
            handles.push(handle);
        }
    }
    for handle in &handles {
        read.add(disk_performance(handle));
    }
    let times = time(|| {
        for handle in &handles {
            // Failures are already counted above.
            let _ = disk_performance(handle);
        }
        Ok(())
    })?;
    write!(
        json,
        "  \"disk_open\": {},\n  \"disk_ioctl\": {},\n  \"disk_ioctl_all\": {{ {times} }},\n",
        opened.json(),
        read.json()
    )?;
    Ok(())
}

fn open_drive(number: u32) -> windows::core::Result<OwnedHandle> {
    let path = HSTRING::from(format!(r"\\.\PhysicalDrive{number}"));
    // SAFETY: `path` is a live, NUL-terminated string. Access 0 reads attributes only.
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
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

fn disk_performance(drive: &OwnedHandle) -> windows::core::Result<DISK_PERFORMANCE> {
    let mut counters = DISK_PERFORMANCE::default();
    let mut length = 0;
    // SAFETY: `drive` is open, the output is writable for the size given, and `length` is live.
    unsafe {
        DeviceIoControl(
            HANDLE(drive.as_raw_handle()),
            IOCTL_DISK_PERFORMANCE,
            None,
            0,
            Some((&raw mut counters).cast()),
            size_of::<DISK_PERFORMANCE>() as u32,
            Some(&mut length),
            None,
        )
    }?;
    Ok(counters)
}

/// An open PDH query, closed on drop together with its counters.
struct Query(PDH_HQUERY);

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the query came from PdhOpenQueryW and is closed only here.
        unsafe { PdhCloseQuery(self.0) };
    }
}

fn pdh(json: &mut String) -> Result<()> {
    let memory_before = private_usage()?;
    let start = Instant::now();
    let mut query = PDH_HQUERY::default();
    // SAFETY: `query` is a live out pointer.
    let status = unsafe { PdhOpenQueryW(None, 0, &mut query) };
    pdh_ok(status, "PdhOpenQueryW")?;
    let query = Query(query);
    let mut counters = Vec::new();
    for path in [
        w!(r"\PhysicalDisk(*)\Disk Read Bytes/sec"),
        w!(r"\PhysicalDisk(*)\Disk Write Bytes/sec"),
        w!(r"\PhysicalDisk(*)\% Idle Time"),
    ] {
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: the query is open, `path` is a static string and `counter` is live.
        let status = unsafe { PdhAddEnglishCounterW(query.0, path, 0, &mut counter) };
        if status != 0 {
            writeln!(json, "  \"pdh\": {{ \"error\": \"0x{status:08X}\" }},")?;
            return Ok(());
        }
        counters.push(counter);
    }
    let collect = || {
        // SAFETY: the query is open.
        let status = unsafe { PdhCollectQueryData(query.0) };
        pdh_ok(status, "PdhCollectQueryData")
    };
    collect()?;
    let set_up = start.elapsed();
    // Rates need two samples taken some time apart.
    std::thread::sleep(Duration::from_millis(100));

    let mut buffer: Vec<u64> = Vec::new();
    let mut items = 0;
    let times = time(|| {
        collect()?;
        for &counter in &counters {
            items = read_counter(counter, &mut buffer)?;
        }
        Ok(())
    })?;
    let memory = private_usage()?.saturating_sub(memory_before);
    writeln!(
        json,
        "  \"pdh\": {{ {times}, \"set_up_ms\": {:.3}, \"private_bytes_added\": {memory}, \
         \"instances\": {items} }},",
        set_up.as_secs_f64() * 1000.0
    )?;
    Ok(())
}

fn read_counter(counter: PDH_HCOUNTER, buffer: &mut Vec<u64>) -> Result<u32> {
    const PDH_MORE_DATA: u32 = 0x8000_07D2;
    /// A rate that needs another sample. Common when two samples are microseconds apart.
    const PDH_INVALID_DATA: u32 = 0xC000_0BC6;
    loop {
        let mut size = (buffer.len() * 8) as u32;
        let mut count = 0;
        let pointer = (!buffer.is_empty()).then(|| buffer.as_mut_ptr().cast());
        // SAFETY: the buffer is absent with size 0, or 8-byte aligned and writable for `size`.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, pointer)
        };
        match status {
            PDH_MORE_DATA => buffer.resize(size as usize / 8 + 64, 0),
            PDH_INVALID_DATA => return Ok(count),
            _ => {
                pdh_ok(status, "PdhGetFormattedCounterArrayW")?;
                return Ok(count);
            }
        }
    }
}

fn pdh_ok(status: u32, call: &str) -> Result<()> {
    if status != 0 {
        bail!("{call} failed: 0x{status:08X}");
    }
    Ok(())
}

fn count_interfaces() -> Result<u32> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: `table` is a live out pointer.
    unsafe { GetIfTable2(&mut table) }
        .ok()
        .context("GetIfTable2")?;
    // SAFETY: the call succeeded, so `table` points to a table, freed once and not used after.
    unsafe {
        let rows = (*table).NumEntries;
        FreeMibTable(table.cast());
        Ok(rows)
    }
}

/// Tries to read what the details panel needs. The texts are dropped; only outcomes are kept.
fn details(id: u32, opened: &mut Tally, paths: &mut Tally, lines: &mut Tally) {
    // SAFETY: takes no pointers.
    let result = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) };
    let Some(handle) = opened.add(result) else {
        return;
    };
    // SAFETY: the handle was just opened here and has no other owner.
    let _owner = unsafe { OwnedHandle::from_raw_handle(handle.0) };

    let mut path = vec![0u16; 32 * 1024];
    let mut length = path.len() as u32;
    // SAFETY: `path` is writable for `length` characters.
    paths.add(unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )
    });
    lines.add(command_line(handle).ok());
}

fn command_line(handle: HANDLE) -> NTSTATUS {
    // A UNICODE_STRING followed by at most 64 KB of text.
    let mut buffer = vec![0u64; (64 * 1024 + 16) / 8];
    let mut length = 0;
    // SAFETY: `handle` is open; `buffer` is 8-byte aligned and writable for the size given.
    unsafe {
        NtQueryInformationProcess(
            handle,
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast::<c_void>(),
            (buffer.len() * 8) as u32,
            &mut length,
        )
    }
}
