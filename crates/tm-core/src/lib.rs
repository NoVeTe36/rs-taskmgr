//! What the task manager knows about processes, without asking Windows for anything.
//!
//! [`Differ`] turns raw counters into rates and a list of changes;
//! [`arrange`], [`arrange_tree`] and [`group_by_app`] turn those into lines on the screen. No I/O, no clock, no threads.

#![forbid(unsafe_code)]

mod differ;
mod folded;
mod group;
mod history;
mod sample;
mod snapshot;
mod startup;
mod targets;
mod tree;
mod view;

pub use differ::{Differ, LONGEST_GAP};
pub use folded::Folded;
pub use group::{AppGroup, group_by_app};
pub use history::{HISTORY, History, Series};
pub use sample::{
    GpuMemory, Memory, ProcessKey, RawAdapter, RawCore, RawDisk, RawGpu, RawProcess, RawSample,
    RawSystem, Volume,
};
pub use snapshot::{
    Change, DiskRate, DiskRow, GpuLoad, NetworkRate, ProcessRow, Snapshot, SystemRow,
};
pub use startup::{StartupSource, Switch, programs, read_switch, write_switch};
pub use targets::{Target, family, is_system, targets};
pub use tree::find_parents;
pub use view::{Column, Sort, TreeRow, arrange, arrange_tree};
