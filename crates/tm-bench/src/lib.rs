//! Measures the task manager: a running process from the outside, and its own code from the inside.

#[cfg(windows)]
pub mod process;
pub mod report;
pub mod timing;
pub mod views;
