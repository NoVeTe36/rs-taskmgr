//! Measures the task manager: a running process from the outside, and its own code from the inside.

pub mod open;
#[cfg(windows)]
pub mod process;
pub mod report;
pub mod snapshot;
pub mod timing;
pub mod views;
