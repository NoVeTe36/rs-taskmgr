//! What the task manager knows about processes, without asking Windows for anything.
//!
//! [`Differ`] turns raw counters into rates and a list of changes. No I/O, no clock, no threads.

#![forbid(unsafe_code)]

mod differ;
mod sample;
mod snapshot;

pub use differ::{Differ, LONGEST_GAP};
pub use sample::{
    Memory, ProcessKey, RawAdapter, RawCore, RawDisk, RawProcess, RawSample, RawSystem,
};
pub use snapshot::{Change, DiskRate, NetworkRate, ProcessRow, Snapshot, SystemRow};
