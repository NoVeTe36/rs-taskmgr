//! Samples the computer on a background thread, so that no caller ever waits for Windows.
//!
//! [`SystemSource`], [`ProcessDetails`] and [`ProcessControl`] are what the platform has to provide.

#![forbid(unsafe_code)]

mod collector;
mod control;
mod source;

pub use collector::{Collector, Pace, WARM_UP};
pub use control::{Closing, ControlError, ElevateError, Left, Priority, ProcessControl};
pub use source::{Details, DetailsError, OpenSource, ProcessDetails, SourceError, SystemSource};
