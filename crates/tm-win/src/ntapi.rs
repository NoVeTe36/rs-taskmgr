//! `NtQuery*` calls that return a list of unknown size.

use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::STATUS_INFO_LENGTH_MISMATCH;

use tm_collector::SourceError;

/// Room for processes that start between two calls.
const SPARE_BYTES: usize = 64 * 1024;
const MAX_ATTEMPTS: usize = 5;

/// Memory for `NtQuery*` results, aligned for any of them. Grows, and is kept for the next call.
#[derive(Debug, Default)]
pub(crate) struct Buffer {
    words: Vec<u64>,
    length: usize,
}

impl Buffer {
    /// The bytes that the last successful call wrote.
    pub(crate) fn bytes(&self) -> &[u8] {
        let words = self.words.as_slice();
        // SAFETY: the pointer and size describe `words`, any initialized memory is valid as bytes,
        // and the result borrows `self`.
        let bytes =
            unsafe { std::slice::from_raw_parts(words.as_ptr().cast(), size_of_val(words)) };
        &bytes[..self.length.min(bytes.len())]
    }

    /// Reads the list of all processes.
    pub(crate) fn read_processes(&mut self) -> Result<(), SourceError> {
        self.length = 0;
        let mut status = STATUS_INFO_LENGTH_MISMATCH;
        for _ in 0..MAX_ATTEMPTS {
            let size = u32::try_from(size_of_val(self.words.as_slice())).unwrap_or(u32::MAX);
            let mut length = 0;
            // SAFETY: `words` is writable for `size` bytes and `length` is a live u32.
            status = unsafe {
                NtQuerySystemInformation(
                    SystemProcessInformation,
                    self.words.as_mut_ptr().cast(),
                    size,
                    &mut length,
                )
            };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                let bytes = length as usize + SPARE_BYTES;
                self.words.resize(bytes.div_ceil(size_of::<u64>()), 0);
                continue;
            }
            if status.is_ok() {
                self.length = length as usize;
                return Ok(());
            }
            break;
        }
        Err(SourceError::Windows {
            call: "NtQuerySystemInformation",
            code: status.0,
        })
    }
}
