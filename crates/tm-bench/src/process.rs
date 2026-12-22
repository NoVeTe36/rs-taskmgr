//! Reads another process's memory, CPU time and sockets through Win32. All FFI of this crate is here.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, FILETIME, HANDLE, NO_ERROR, WAIT_OBJECT_0,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::{
    GetProcessHandleCount, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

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
