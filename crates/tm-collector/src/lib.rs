//! Samples the computer on a background thread, so that no caller ever waits for Windows.
//!
//! [`SystemSource`] and [`ProcessDetails`] are what the platform has to provide.

#![forbid(unsafe_code)]

mod collector;
mod source;

pub use collector::{Collector, Pace, WARM_UP};
pub use source::{Details, DetailsError, OpenSource, ProcessDetails, SourceError, SystemSource};
