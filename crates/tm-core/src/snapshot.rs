//! What the UI shows. A rate is `None` while there is nothing to compare with.

use std::ffi::OsStr;
use std::sync::Arc;
use std::time::Duration;

use crate::folded::Folded;
use crate::sample::{GpuMemory, Memory, ProcessKey, Volume};

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessRow {
    pub key: ProcessKey,
    pub parent: Option<ProcessKey>,
    pub name: Arc<OsStr>,
    pub image_path: Option<Arc<OsStr>>,
    /// Whether it runs in the background for the whole computer, as the services of Windows do.
    pub is_service: bool,
    pub folded: Arc<Folded>,
    /// 100 is every core busy. Always `None` for the idle process: its time is not load.
    pub cpu_percent: Option<f32>,
    pub working_set: u64,
    pub private_bytes: u64,
    /// Bytes read and written per second, to anything: files, network, pipes.
    pub io_per_sec: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiskRow {
    /// N in `PhysicalDriveN`.
    pub id: u32,
    pub rate: Option<DiskRate>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiskRate {
    pub read_per_sec: u64,
    pub write_per_sec: u64,
    pub busy_percent: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkRate {
    pub received_per_sec: u64,
    pub sent_per_sec: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpuLoad {
    pub luid: u64,
    pub name: Arc<str>,
    /// How busy its busiest engine is.
    pub busy_percent: Option<f32>,
    pub dedicated: GpuMemory,
    pub shared: GpuMemory,
    /// Tenths of a degree Celsius.
    pub temperature: Option<u32>,
}

/// The whole machine. `None` also means that Windows would not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemRow {
    pub cpu_percent: Option<f32>,
    /// One entry per logical processor, or none while there is nothing to compare with.
    pub core_percent: Vec<f32>,
    pub memory: Option<Memory>,
    pub disks: Option<Vec<DiskRow>>,
    pub volumes: Vec<Volume>,
    pub network: Option<NetworkRate>,
    pub gpus: Vec<GpuLoad>,
}

/// What differs from the snapshot just before this one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub added: Vec<ProcessKey>,
    pub removed: Vec<ProcessKey>,
    pub changed: Vec<ProcessKey>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// 1 for the first snapshot, then one more each time.
    pub seq: u64,
    pub at: Duration,
    pub processes: Vec<ProcessRow>,
    pub system: SystemRow,
    pub change: Change,
}

impl Snapshot {
    /// Whether [`change`](Self::change) applies to snapshot `seen`. If not, rebuild everything.
    #[must_use]
    pub fn follows(&self, seen: u64) -> bool {
        self.seq == seen + 1
    }
}
