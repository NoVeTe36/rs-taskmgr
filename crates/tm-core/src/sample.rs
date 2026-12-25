//! Counters as Windows reports them. CPU times are in 100 ns units, sizes in bytes.

use std::ffi::OsStr;
use std::sync::Arc;
use std::time::Duration;

/// Names one process for good. Windows reuses process ids, but not with the same creation time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProcessKey {
    pub pid: u32,
    /// 100 ns units since 1601, UTC.
    pub created: u64,
}

/// The [`RawProcess::session`] of the services.
pub(crate) const SERVICES: u32 = 0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawProcess {
    pub key: ProcessKey,
    /// Can name a process that has ended, or a newer one that reused its id.
    pub parent_pid: u32,
    pub name: Arc<OsStr>,
    pub image_path: Option<Arc<OsStr>>,
    /// The sign-in that it belongs to. 0 is that of the services, where nobody signs in.
    pub session: u32,
    pub cpu_time: u64,
    pub working_set: u64,
    pub private_bytes: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
}

/// Time one logical processor has spent in each state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawCore {
    pub idle: u64,
    /// Includes `idle`.
    pub kernel: u64,
    pub user: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub commit_used: u64,
    pub commit_limit: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawDisk {
    /// N in `PhysicalDriveN`.
    pub id: u32,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub idle: u64,
    /// When the disk was read, in the same units as `idle`.
    pub clock: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawAdapter {
    pub luid: u64,
    pub received: u64,
    pub sent: u64,
}

/// A drive letter, and the disk that it is on. A drive across several disks has none here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub letter: char,
    /// N in `PhysicalDriveN`.
    pub disk: u32,
}

/// Bytes of memory that a graphics adapter uses, and how many it can.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuMemory {
    pub used: u64,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawGpu {
    pub luid: u64,
    pub name: Arc<str>,
    /// For each engine, how long it has worked, in 100 ns units.
    pub engines: Vec<u64>,
    /// On the adapter itself.
    pub dedicated: GpuMemory,
    /// In the memory of the computer.
    pub shared: GpuMemory,
    /// Tenths of a degree Celsius, if the driver tells.
    pub temperature: Option<u32>,
}

/// Whole-machine counters. A part that could not be read is `None`, or empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawSystem {
    pub cores: Vec<RawCore>,
    pub memory: Option<Memory>,
    pub disks: Option<Vec<RawDisk>>,
    pub volumes: Vec<Volume>,
    pub adapters: Option<Vec<RawAdapter>>,
    pub gpus: Vec<RawGpu>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawSample {
    /// Time since any fixed moment, on a clock that never goes back.
    pub at: Duration,
    pub processes: Vec<RawProcess>,
    pub system: RawSystem,
}
