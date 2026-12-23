//! Samples the computer on a background thread, so that no caller ever waits for Windows.
//!
//! [`SystemSource`], [`ProcessDetails`], [`ProcessControl`] and [`IconSource`] are what the platform has to provide.

#![forbid(unsafe_code)]

mod collector;
mod control;
mod icon;
mod source;

pub use collector::{Collector, Pace, WARM_UP};
pub use control::{Closing, ControlError, ElevateError, Left, Priority, ProcessControl};
pub use icon::{Icon, IconSource, OpenIcons};
pub use source::{Details, DetailsError, OpenSource, ProcessDetails, SourceError, SystemSource};
