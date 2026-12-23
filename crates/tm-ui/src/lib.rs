//! The window of the task manager. It never asks Windows for numbers: [`Services`] does.

#![forbid(unsafe_code)]

#[cfg(windows)]
mod app;

#[cfg(windows)]
pub use app::{Services, UiError, run};
