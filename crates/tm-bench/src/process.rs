//! Reads another process's memory, CPU time and sockets through Win32. All FFI of this crate is here.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, FILETIME, HANDLE, HLOCAL, LocalFree, NO_ERROR,
    WAIT_OBJECT_0,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::{
    GetProcessHandleCount, GetProcessTimes, GetThreadDescription, OpenProcess, OpenThread,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, THREAD_QUERY_LIMITED_INFORMATION,
    WaitForSingleObject,
};
use windows::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};

use crate::report::Sample;

#[derive(Debug, thiserror::Error)]
pub enum BenchError {
    #[error("process {pid} is not running")]
    ProcessGone { pid: u32 },
    #[error("this version of Windows does not report the private working set")]
    NoPrivateWorkingSet,
    #[error("{call} failed for process {pid}")]
    Windows {
        call: &'static str,
        pid: u32,
        #[source]
        source: windows::core::Error,
    },
}

/// A process held open, so that its id cannot be reused while it is measured.
pub struct Process {
    pid: u32,
    handle: HANDLE,
    opened: Instant,
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: `handle` came from OpenProcess, is owned by `self` and is closed only here.
        // A failure leaves nothing to recover.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

impl Process {
    pub fn open(pid: u32) -> Result<Self, BenchError> {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        // SAFETY: takes no pointers; the handle returned is owned by the new `Process`.
        let handle = unsafe { OpenProcess(access, false, pid) }.map_err(|source| {
            use windows::Win32::Foundation::ERROR_INVALID_PARAMETER;
            if source.code() == ERROR_INVALID_PARAMETER.to_hresult() {
                BenchError::ProcessGone { pid }
            } else {
                BenchError::Windows {
                    call: "OpenProcess",
                    pid,
                    source,
                }
            }
        })?;
        Ok(Self {
            pid,
            handle,
            opened: Instant::now(),
        })
    }

    /// Processor cycles that the process has used in its whole life. Unlike the times of
    /// `GetProcessTimes`, which can come in whole clock ticks, these are counted at each switch.
    pub fn cycles(&self) -> Result<u64, BenchError> {
        let mut cycles = 0;
        // SAFETY: `handle` is open and `cycles` is a live u64.
        unsafe { QueryProcessCycleTime(self.handle, &mut cycles) }
            .map_err(self.error("QueryProcessCycleTime"))?;
        Ok(cycles)
    }

    /// Name and used cycles of each thread that runs now, by thread id.
    pub fn threads(&self) -> Result<BTreeMap<u32, (String, u64)>, BenchError> {
        // SAFETY: takes no pointers; the handle returned is owned by `list`.
        let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }
            .map(Handle)
            .map_err(self.error("CreateToolhelp32Snapshot"))?;
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..THREADENTRY32::default()
        };
        let mut threads = BTreeMap::new();
        // SAFETY: `list` is an open snapshot, and `entry` is live and says its own size.
        let mut found = unsafe { Thread32First(list.0, &mut entry) };
        while found.is_ok() {
            // A thread that has ended since the snapshot is left out.
            if entry.th32OwnerProcessID == self.pid
                && let Ok(thread) = read_thread(entry.th32ThreadID)
            {
                threads.insert(entry.th32ThreadID, thread);
            }
            // SAFETY: as above.
            found = unsafe { Thread32Next(list.0, &mut entry) };
        }
        Ok(threads)
    }

    /// Measures CPU over `window`, then memory and sockets at its end.
    pub fn sample(&self, window: Duration) -> Result<Sample, BenchError> {
        self.check_running()?;
        let started = Instant::now();
        let cpu_before = self.cpu_time()?;
        std::thread::sleep(window);
        let cpu_time = self.cpu_time()?;
        let cpu = cpu_time.saturating_sub(cpu_before);
        let elapsed = started.elapsed();
        let at = self.opened.elapsed();
        let sample = Sample {
            private_working_set: self.private_working_set()?,
            cpu_percent: 100.0 * cpu.as_secs_f64() / elapsed.as_secs_f64(),
            sockets: self.sockets()?,
            handles: self.handles()?,
            at,
            cpu_time,
        };
        // The counters of a process that has just exited read as zero.
        self.check_running()?;
        Ok(sample)
    }

    fn check_running(&self) -> Result<(), BenchError> {
        // SAFETY: `handle` is open with PROCESS_SYNCHRONIZE for as long as `self` lives.
        if unsafe { WaitForSingleObject(self.handle, 0) } == WAIT_OBJECT_0 {
            return Err(BenchError::ProcessGone { pid: self.pid });
        }
        Ok(())
    }

    fn error(&self, call: &'static str) -> impl FnOnce(windows::core::Error) -> BenchError {
        let pid = self.pid;
        move |source| BenchError::Windows { call, pid, source }
    }

    fn cpu_time(&self) -> Result<Duration, BenchError> {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: `handle` is open and the four pointers are distinct, live FILETIMEs.
        unsafe { GetProcessTimes(self.handle, created, exited, kernel, user) }
            .map_err(self.error("GetProcessTimes"))?;
        let ticks = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        Ok(Duration::from_nanos(100 * (ticks(kernel) + ticks(user))))
    }

    fn private_working_set(&self) -> Result<u64, BenchError> {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        counters.cb = size;
        // SAFETY: `counters` is writable for `size` bytes, and `cb` tells the function which of
        // the PROCESS_MEMORY_COUNTERS layouts it was given.
        unsafe { GetProcessMemoryInfo(self.handle, (&raw mut counters).cast(), size) }
            .map_err(self.error("GetProcessMemoryInfo"))?;
        // A running process always has some: zero means the field was never filled in, or that the
        // process has just exited.
        if counters.PrivateWorkingSetSize == 0 {
            self.check_running()?;
            return Err(BenchError::NoPrivateWorkingSet);
        }
        Ok(counters.PrivateWorkingSetSize as u64)
    }

    fn handles(&self) -> Result<u32, BenchError> {
        let mut count = 0;
        // SAFETY: `handle` is open and `count` is a live u32.
        unsafe { GetProcessHandleCount(self.handle, &mut count) }
            .map_err(self.error("GetProcessHandleCount"))?;
        Ok(count)
    }

    fn sockets(&self) -> Result<u32, BenchError> {
        let tcp = |family: u32, buffer: Option<*mut c_void>, size: &mut u32| {
            // SAFETY: `read_table` passes either no buffer or one writable for `*size` bytes.
            unsafe { GetExtendedTcpTable(buffer, size, false, family, TCP_TABLE_OWNER_PID_ALL, 0) }
        };
        let udp = |family: u32, buffer: Option<*mut c_void>, size: &mut u32| {
            // SAFETY: as for `tcp`.
            unsafe { GetExtendedUdpTable(buffer, size, false, family, UDP_TABLE_OWNER_PID, 0) }
        };
        let (v4, v6) = (u32::from(AF_INET.0), u32::from(AF_INET6.0));
        let tables = [
            self.count_rows::<MIB_TCPROW_OWNER_PID>("GetExtendedTcpTable", |b, s| tcp(v4, b, s))?,
            self.count_rows::<MIB_TCP6ROW_OWNER_PID>("GetExtendedTcpTable", |b, s| tcp(v6, b, s))?,
            self.count_rows::<MIB_UDPROW_OWNER_PID>("GetExtendedUdpTable", |b, s| udp(v4, b, s))?,
            self.count_rows::<MIB_UDP6ROW_OWNER_PID>("GetExtendedUdpTable", |b, s| udp(v6, b, s))?,
        ];
        Ok(tables.iter().sum())
    }

    /// Counts this process's rows in a table laid out as a `u32` row count followed by `Row`s.
    fn count_rows<Row: OwnedRow>(
        &self,
        call: &'static str,
        read: impl Fn(Option<*mut c_void>, &mut u32) -> u32,
    ) -> Result<u32, BenchError> {
        const WORD: usize = size_of::<u32>();
        const { assert!(align_of::<Row>() == WORD && size_of::<Row>().is_multiple_of(WORD)) };

        let mut buffer: Vec<u32> = Vec::new();
        loop {
            let mut size = (buffer.len() * WORD) as u32;
            let pointer = (!buffer.is_empty()).then(|| buffer.as_mut_ptr().cast());
            let status = read(pointer, &mut size);
            if status == ERROR_INSUFFICIENT_BUFFER.0 {
                // The table can grow before the next call, so ask for some room to spare.
                buffer.resize(size as usize / WORD + 256, 0);
                continue;
            }
            if status != NO_ERROR.0 {
                let code = windows::core::HRESULT::from_win32(status);
                return Err(self.error(call)(code.into()));
            }
            let Some((&count, rows)) = buffer.split_first() else {
                return Ok(0);
            };
            let owned = rows
                .chunks_exact(size_of::<Row>() / WORD)
                .take(count as usize)
                .filter(|row| row.get(Row::PID_WORD) == Some(&self.pid))
                .count();
            return Ok(owned as u32);
        }
    }
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by `self` and is closed only here. A failure leaves nothing to
        // recover.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn read_thread(id: u32) -> windows::core::Result<(String, u64)> {
    // SAFETY: takes no pointers; the handle returned is owned by `thread`.
    let thread = Handle(unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) }?);
    let mut cycles = 0;
    // SAFETY: `thread` is open and `cycles` is a live u64.
    unsafe { QueryThreadCycleTime(thread.0, &mut cycles) }?;
    // SAFETY: `thread` is open.
    let name = unsafe { GetThreadDescription(thread.0) }?;
    // SAFETY: on success, `name` is a string that ends with a zero.
    let text = unsafe { name.to_string() }.unwrap_or_default();
    // SAFETY: GetThreadDescription allocates `name` with LocalAlloc, and nothing else frees it.
    unsafe { LocalFree(Some(HLOCAL(name.0.cast()))) };
    Ok((text, cycles))
}

/// The clock in which Windows counts the cycles of a process.
#[must_use]
pub fn cycle_clock() -> u64 {
    // SAFETY: every x86-64 processor has this instruction, and it only reads a counter.
    unsafe { std::arch::x86_64::_rdtsc() }
}

/// Opens process `pid` and samples it once.
pub fn sample(pid: u32, window: Duration) -> Result<Sample, BenchError> {
    Process::open(pid)?.sample(window)
}

/// A socket table row, read as `u32` words.
trait OwnedRow {
    /// Which word holds `dwOwningPid`.
    const PID_WORD: usize;
}

macro_rules! owned_row {
    ($($row:ty),*) => {$(
        impl OwnedRow for $row {
            const PID_WORD: usize = std::mem::offset_of!($row, dwOwningPid) / size_of::<u32>();
        }
    )*};
}

owned_row!(
    MIB_TCPROW_OWNER_PID,
    MIB_TCP6ROW_OWNER_PID,
    MIB_UDPROW_OWNER_PID,
    MIB_UDP6ROW_OWNER_PID
);
