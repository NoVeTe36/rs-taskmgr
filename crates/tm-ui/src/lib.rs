//! The window of the task manager. It never asks Windows for numbers: [`Services`] does.

#![forbid(unsafe_code)]

#[cfg(windows)]
mod actions;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod bars;
#[cfg(windows)]
mod chart;
#[cfg(windows)]
mod confirm;
#[cfg(windows)]
mod control;
#[cfg(windows)]
mod details;
#[cfg_attr(not(windows), allow(dead_code))]
mod format;
#[cfg_attr(not(windows), allow(dead_code))]
mod heat;
#[cfg(windows)]
mod icons;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod list;
#[cfg(windows)]
mod machine;
#[cfg(all(windows, feature = "measure"))]
mod measure;
#[cfg(windows)]
mod menu;
#[cfg(windows)]
mod panel;
#[cfg(windows)]
mod performance;
#[cfg_attr(not(windows), allow(dead_code))]
mod scrollbar;
#[cfg(windows)]
mod startup;
#[cfg_attr(not(windows), allow(dead_code))]
mod table;
#[cfg(windows)]
mod text;
#[cfg(windows)]
mod theme;

#[cfg(windows)]
pub use actions::{Elevate, Locate};
#[cfg(windows)]
pub use app::{Page, Platform, Services, UiError, run};
#[cfg(all(windows, feature = "measure"))]
pub use measure::{Measured, reached, run_measured};
#[cfg(windows)]
pub use startup::OpenSettings;
