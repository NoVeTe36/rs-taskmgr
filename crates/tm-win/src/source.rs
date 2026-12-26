use std::time::Instant;

use tm_collector::{SourceError, SystemSource};
use tm_core::{ProcessKey, RawProcess, RawSample};

use crate::process::this_process;
use crate::processes::ProcessReader;
use crate::system::SystemReader;

/// How far this process's private bytes may be from what the documented call says.
const PRIVATE_BYTES_TOLERANCE: u64 = 1 << 20;
/// Other threads can allocate and free while the list is read, so one mismatch proves nothing.
const CHECK_ATTEMPTS: usize = 10;

/// Reads all processes and the whole-machine counters from Windows.
#[derive(Debug)]
pub struct WindowsSource {
    /// Keeps counting while the computer sleeps, so that a sleep shows as a long gap.
    started: Instant,
    processes: ProcessReader,
    system: SystemReader,
}

impl WindowsSource {
    /// Takes samples to check them against documented calls: the list of processes has fields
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
        // The first read makes room for the list, so that the next ones hardly allocate.
        source.sample(&mut sample)?;
        for _ in 0..CHECK_ATTEMPTS {
            let (key, before) = documented()?;
            // Without the rest of the machine: the longer this takes, the more often another
            // thread allocates and frees in between, which neither documented number shows.
            source.processes.read(&mut sample.processes)?;
            let (_, after) = documented()?;
            let expected = before.min(after).saturating_sub(PRIVATE_BYTES_TOLERANCE)
                ..=before.max(after).saturating_add(PRIVATE_BYTES_TOLERANCE);
            let agrees = |process: &RawProcess| {
                process.key == key && expected.contains(&process.private_bytes)
            };
            if sample.processes.iter().any(agrees) {
                return Ok(source);
            }
        }
        Err(SourceError::Unsupported {
            reason: "the list of processes has an unknown layout".into(),
        })
    }
}

fn documented() -> Result<(ProcessKey, u64), SourceError> {
    this_process().map_err(|error| SourceError::Windows {
        call: "GetProcessMemoryInfo",
        code: error.code().0,
    })
}

impl SystemSource for WindowsSource {
    fn sample(&mut self, sample: &mut RawSample) -> Result<(), SourceError> {
        self.processes.read(&mut sample.processes)?;
        sample.at = self.started.elapsed();
        self.system.read(&mut sample.system);
        Ok(())
    }
}
