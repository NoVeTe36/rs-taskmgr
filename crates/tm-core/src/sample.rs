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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawProcess {
    pub key: ProcessKey,
    /// Can name a process that has ended, or a newer one that reused its id.
    pub parent_pid: u32,
    pub name: Arc<OsStr>,
    pub image_path: Option<Arc<OsStr>>,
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

/// Whole-machine counters. A part that could not be read is `None`, or empty for `cores`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawSystem {
    pub cores: Vec<RawCore>,
    pub memory: Option<Memory>,
    pub disks: Option<Vec<RawDisk>>,
    pub adapters: Option<Vec<RawAdapter>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawSample {
    /// Time since any fixed moment, on a clock that never goes back.
    pub at: Duration,
    pub processes: Vec<RawProcess>,
    pub system: RawSystem,
}
