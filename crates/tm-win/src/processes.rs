//! The list of processes, with names and paths that are read only once.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::Arc;

use tm_collector::SourceError;
use tm_core::{ProcessKey, RawProcess};

use crate::ntapi::Buffer;
use crate::parse::{Entry, ParseError, entries};
use crate::process::{Process, idle_name, os_string};

/// What never changes while a process runs.
#[derive(Debug)]
struct Identity {
    name: Arc<OsStr>,
    /// `None` also if Windows does not let this user see it.
    image_path: Option<Arc<OsStr>>,
}

#[derive(Debug, Default)]
pub(crate) struct ProcessReader {
    buffer: Buffer,
    known: HashMap<ProcessKey, Identity>,
    /// Emptied and refilled on each read, which drops the processes that have ended.
    still_running: HashMap<ProcessKey, Identity>,
}

impl ProcessReader {
    /// Overwrites `processes`.
    pub(crate) fn read(&mut self, processes: &mut Vec<RawProcess>) -> Result<(), SourceError> {
        processes.clear();
        self.buffer.read_processes()?;
        let bytes = self.buffer.bytes();
        self.still_running.clear();
        for entry in entries(bytes, bytes.as_ptr().addr()) {
            let entry = entry.map_err(unsupported)?;
            let numbers = entry.process;
            let key = ProcessKey {
                pid: numbers.pid,
                created: numbers.created,
            };
            let identity = self
                .known
                .remove(&key)
                .unwrap_or_else(|| identify(key, &entry));
            processes.push(RawProcess {
                key,
                parent_pid: numbers.parent_pid,
                name: identity.name.clone(),
                image_path: identity.image_path.clone(),
                session: numbers.session,
                cpu_time: numbers.cpu_time,
                working_set: numbers.working_set,
                private_bytes: numbers.private_bytes,
                read_bytes: numbers.read_bytes,
                write_bytes: numbers.write_bytes,
            });
            self.still_running.insert(key, identity);
        }
        std::mem::swap(&mut self.known, &mut self.still_running);
        Ok(())
    }
}

/// Whether every thread of a process waits to be resumed. `false` if it has ended.
pub(crate) fn is_suspended(key: ProcessKey) -> Result<bool, SourceError> {
    let mut buffer = Buffer::default();
    buffer.read_processes()?;
    let bytes = buffer.bytes();
    for entry in entries(bytes, bytes.as_ptr().addr()) {
        let entry = entry.map_err(unsupported)?;
        if (entry.process.pid, entry.process.created) == (key.pid, key.created) {
            return Ok(entry.is_suspended());
        }
    }
    Ok(false)
}

fn identify(key: ProcessKey, entry: &Entry<'_>) -> Identity {
    if key.pid == 0 {
        return Identity {
            name: idle_name().into(),
            image_path: None,
        };
    }
    Identity {
        name: os_string(entry.name_utf16).into(),
        image_path: Process::open(key)
            .ok()
            .and_then(|process| process.image_path().ok())
            .map(Into::into),
    }
}

fn unsupported(error: ParseError) -> SourceError {
    SourceError::Unsupported {
        reason: error.to_string(),
    }
}
