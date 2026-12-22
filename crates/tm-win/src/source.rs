use std::time::Instant;

use tm_collector::{SourceError, SystemSource};
use tm_core::RawSample;

use crate::process::this_process;
use crate::processes::ProcessReader;
use crate::system::SystemReader;

/// How far this process's private bytes may be from what the documented call says.
const PRIVATE_BYTES_TOLERANCE: u64 = 1 << 20;

/// Reads all processes and the whole-machine counters from Windows.
#[derive(Debug)]
pub struct WindowsSource {
    /// Keeps counting while the computer sleeps, so that a sleep shows as a long gap.
    started: Instant,
    processes: ProcessReader,
    system: SystemReader,
}

impl WindowsSource {
    /// Takes one sample to check it against documented calls: the list of processes has fields
    /// that Microsoft may move. Takes a few milliseconds.
    ///
    /// # Errors
    ///
    /// [`SourceError::Unsupported`] if the numbers do not agree.
    pub fn new() -> Result<Self, SourceError> {
        let mut source = Self {
            started: Instant::now(),
            processes: ProcessReader::default(),
            system: SystemReader::default(),
        };
        let mut sample = RawSample::default();
        // The second read finds its memory in place, so private bytes hardly change after it.
        source.sample(&mut sample)?;
        source.sample(&mut sample)?;
        let (key, private_bytes) = this_process().map_err(|error| SourceError::Windows {
            call: "GetProcessMemoryInfo",
            code: error.code().0,
        })?;
        let is_right = sample.processes.iter().any(|process| {
            process.key == key
                && process.private_bytes.abs_diff(private_bytes) <= PRIVATE_BYTES_TOLERANCE
        });
        if is_right {
            Ok(source)
        } else {
            Err(SourceError::Unsupported {
                reason: "the list of processes has an unknown layout".into(),
            })
        }
    }
}

impl SystemSource for WindowsSource {
    fn sample(&mut self, sample: &mut RawSample) -> Result<(), SourceError> {
        self.processes.read(&mut sample.processes)?;
        sample.at = self.started.elapsed();
        self.system.read(&mut sample.system);
        Ok(())
    }
}
