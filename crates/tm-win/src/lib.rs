//! Reads processes and whole-machine counters from Windows. Everything Win32 is in this crate.
//!
//! Only x64 Windows. It never needs administrator rights, and never reads the memory of another
//! process.

#[cfg(windows)]
mod control;
#[cfg(windows)]
mod details;
#[cfg(windows)]
mod elevate;
#[cfg(windows)]
mod explorer;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod message;
#[cfg(windows)]
mod ntapi;
// On other systems only its tests use it.
#[cfg_attr(not(windows), allow(dead_code))]
mod parse;
#[cfg(windows)]
mod process;
#[cfg(windows)]
mod processes;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod shortcut;
#[cfg(windows)]
mod source;
#[cfg(windows)]
mod startup;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod version;

#[cfg(windows)]
pub use control::WindowsControl;
#[cfg(windows)]
pub use details::WindowsDetails;
#[cfg(windows)]
pub use elevate::{is_elevated, parent_id, reach_system_processes, run_elevated};
#[cfg(windows)]
pub use explorer::{open_startup_settings, show_in_folder};
#[cfg(windows)]
pub use icon::WindowsIcons;
#[cfg(windows)]
pub use message::show_error;
#[cfg(windows)]
pub use source::WindowsSource;
#[cfg(windows)]
pub use startup::WindowsStartup;
#[cfg(windows)]
pub use version::has_mica;
