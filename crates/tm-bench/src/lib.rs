//! Measures another process from the outside: memory, CPU and sockets.

#[cfg(windows)]
pub mod process;
pub mod report;
