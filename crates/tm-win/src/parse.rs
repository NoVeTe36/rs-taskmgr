//! Reads the x64 `SYSTEM_PROCESS_INFORMATION` list, in safe code.
//!
//! Microsoft documents only some of its fields. The offsets come from System Informer's headers,
//! and `WindowsSource::new` checks them against documented calls.

// Offsets in an entry.
const NEXT_ENTRY_OFFSET: usize = 0;
const NUMBER_OF_THREADS: usize = 4;
const CREATE_TIME: usize = 32;
const USER_TIME: usize = 40;
const KERNEL_TIME: usize = 48;
const IMAGE_NAME_LENGTH: usize = 56;
const IMAGE_NAME_BUFFER: usize = 64;
const UNIQUE_PROCESS_ID: usize = 80;
const INHERITED_FROM_UNIQUE_PROCESS_ID: usize = 88;
const SESSION_ID: usize = 100;
const WORKING_SET_SIZE: usize = 144;
const PRIVATE_PAGE_COUNT: usize = 200;
const READ_TRANSFER_COUNT: usize = 232;
const WRITE_TRANSFER_COUNT: usize = 240;
/// Size of an entry without its threads and its name.
const FIXED_SIZE: usize = 256;

// The threads of a process follow its entry, each with these fields.
const THREAD_SIZE: usize = 80;
const THREAD_STATE: usize = 68;
const THREAD_WAIT_REASON: usize = 72;
const WAITING: [u8; 4] = 5u32.to_le_bytes();
/// `Suspended` and `WrSuspended`.
const SUSPENDED: [[u8; 4]; 2] = [5u32.to_le_bytes(), 12u32.to_le_bytes()];

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ParseError {
    #[error("the entry at {offset} runs past the end of the list")]
    Truncated { offset: usize },
    #[error("the entry at {offset} overlaps the next one")]
    Overlap { offset: usize },
    #[error("the name of the entry at {offset} is outside the list")]
    NameOutside { offset: usize },
}

/// The numbers of a `RawProcess`, under the same names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RawProcessNumbers {
    pub pid: u32,
    pub created: u64,
    pub parent_pid: u32,
    pub session: u32,
    pub cpu_time: u64,
    pub working_set: u64,
    pub private_bytes: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry<'a> {
    pub process: RawProcessNumbers,
    /// Little-endian UTF-16, not always valid. An even number of bytes.
    pub name_utf16: &'a [u8],
    /// [`THREAD_SIZE`] bytes for each thread.
    threads: &'a [u8],
}

impl Entry<'_> {
    /// Whether every thread waits to be resumed.
    pub fn is_suspended(&self) -> bool {
        let (threads, _) = self.threads.as_chunks::<THREAD_SIZE>();
        let is_suspended = |thread: &[u8; THREAD_SIZE]| {
            thread[THREAD_STATE..].starts_with(&WAITING)
                && SUSPENDED.contains(&[0, 1, 2, 3].map(|at| thread[THREAD_WAIT_REASON + at]))
        };
        !threads.is_empty() && threads.iter().all(is_suspended)
    }
}

/// Reads the entries of `buffer`, which was filled when it was at address `base`.
///
/// Ends after the first error.
pub(crate) fn entries(
    buffer: &[u8],
    base: usize,
) -> impl Iterator<Item = Result<Entry<'_>, ParseError>> {
    let mut next = Some(0);
    std::iter::from_fn(move || {
        let offset = next.take()?;
        Some(entry(buffer, base, offset).map(|(entry, step)| {
            next = step.map(|step| offset + step);
            entry
        }))
    })
}

/// The entry at `offset`, and how far the one after it is.
fn entry(
    buffer: &[u8],
    base: usize,
    offset: usize,
) -> Result<(Entry<'_>, Option<usize>), ParseError> {
    let fields: &[u8; FIXED_SIZE] = buffer
        .get(offset..)
        .and_then(<[u8]>::first_chunk)
        .ok_or(ParseError::Truncated { offset })?;
    let step = match number(fields, NEXT_ENTRY_OFFSET) as u32 as usize {
        0 => None,
        step if step < FIXED_SIZE => return Err(ParseError::Overlap { offset }),
        step => Some(step),
    };

    let name_length = usize::from(number(fields, IMAGE_NAME_LENGTH) as u16);
    let name_utf16 = if name_length == 0 {
        &[]
    } else {
        (number(fields, IMAGE_NAME_BUFFER) as usize)
            .checked_sub(base)
            .and_then(|start| buffer.get(start..start.checked_add(name_length)?))
            .filter(|name| name.len().is_multiple_of(2))
            .ok_or(ParseError::NameOutside { offset })?
    };
    let count = (number(fields, NUMBER_OF_THREADS) as u32 as usize).saturating_mul(THREAD_SIZE);
    let after = buffer.get(offset + FIXED_SIZE..).unwrap_or_default();
    // Only one action needs them, so a strange count is no reason to give up the list.
    let threads = after.get(..count).unwrap_or_default();
    let process = RawProcessNumbers {
        // Process ids are 32-bit numbers in pointer-sized fields.
        pid: number(fields, UNIQUE_PROCESS_ID) as u32,
        created: number(fields, CREATE_TIME),
        parent_pid: number(fields, INHERITED_FROM_UNIQUE_PROCESS_ID) as u32,
        session: number(fields, SESSION_ID) as u32,
        cpu_time: number(fields, USER_TIME).saturating_add(number(fields, KERNEL_TIME)),
        working_set: number(fields, WORKING_SET_SIZE),
        // Bytes, whatever its Windows name says.
        private_bytes: number(fields, PRIVATE_PAGE_COUNT),
        read_bytes: number(fields, READ_TRANSFER_COUNT),
        write_bytes: number(fields, WRITE_TRANSFER_COUNT),
    };
    Ok((
        Entry {
            process,
            name_utf16,
            threads,
        },
        step,
    ))
}

/// The eight bytes at `offset`. Shorter fields are the low part of it.
fn number(fields: &[u8; FIXED_SIZE], offset: usize) -> u64 {
    let mut bytes = [0; 8];
    bytes.copy_from_slice(&fields[offset..offset + 8]);
    u64::from_le_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: usize = 0x7000_0000;

    fn put(buffer: &mut [u8], offset: usize, value: u64) {
        buffer[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// Entries with ids 100, 101 and so on, each followed by its name.
    fn list(names: &[&[u8]]) -> Vec<u8> {
        let mut buffer = Vec::new();
        for (number, name) in names.iter().enumerate() {
            let start = buffer.len();
            let size = (FIXED_SIZE + name.len()).next_multiple_of(8);
            buffer.resize(start + size, 0);
            let entry = &mut buffer[start..];
            let is_last = number + 1 == names.len();
            put(
                entry,
                NEXT_ENTRY_OFFSET,
                if is_last { 0 } else { size as u64 },
            );
            // Garbage around the fields must not leak into them.
            entry[4..8].fill(0xFF);
            put(
                entry,
                IMAGE_NAME_LENGTH,
                0xFFFF_FFFF_FFFF_0000 | name.len() as u64,
            );
            put(entry, IMAGE_NAME_BUFFER, (BASE + start + FIXED_SIZE) as u64);
            put(entry, UNIQUE_PROCESS_ID, 100 + number as u64);
            entry[FIXED_SIZE..FIXED_SIZE + name.len()].copy_from_slice(name);
        }
        buffer
    }

    fn read(buffer: &[u8]) -> Result<Vec<Entry<'_>>, ParseError> {
        entries(buffer, BASE).collect()
    }

    #[test]
    fn reads_two_processes() {
        let (first, second) = (utf16("a.exe"), utf16("đồ họa.exe"));
        let mut buffer = list(&[&first, &second]);
        for (offset, value) in [
            (CREATE_TIME, 1),
            (USER_TIME, 20),
            (KERNEL_TIME, 300),
            (INHERITED_FROM_UNIQUE_PROCESS_ID, 4),
            (SESSION_ID, 9),
            (WORKING_SET_SIZE, 5),
            (PRIVATE_PAGE_COUNT, 6),
            (READ_TRANSFER_COUNT, 7),
            (WRITE_TRANSFER_COUNT, 8),
        ] {
            put(&mut buffer, offset, value);
        }
        let entries = read(&buffer).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[0].process,
            RawProcessNumbers {
                pid: 100,
                created: 1,
                parent_pid: 4,
                session: 9,
                cpu_time: 320,
                working_set: 5,
                private_bytes: 6,
                read_bytes: 7,
                write_bytes: 8,
            }
        );
        assert_eq!(entries[0].name_utf16, first);
        assert_eq!(entries[1].process.pid, 101);
        assert_eq!(entries[1].name_utf16, second);
    }

    #[test]
    fn next_entry_outside_the_list_is_an_error() {
        let mut buffer = list(&[&[], &[]]);
        put(&mut buffer, NEXT_ENTRY_OFFSET, 264);
        assert_eq!(read(&buffer), Err(ParseError::Truncated { offset: 264 }));
        put(&mut buffer, NEXT_ENTRY_OFFSET, u32::MAX.into());
        let offset = u32::MAX as usize;
        assert_eq!(read(&buffer), Err(ParseError::Truncated { offset }));
    }

    #[test]
    fn next_entry_inside_this_one_is_an_error() {
        let mut buffer = list(&[&[], &[]]);
        put(&mut buffer, NEXT_ENTRY_OFFSET, 248);
        assert_eq!(read(&buffer), Err(ParseError::Overlap { offset: 0 }));
    }

    #[test]
    fn short_or_empty_list_is_an_error() {
        let buffer = list(&[&[]]);
        let error = Err(ParseError::Truncated { offset: 0 });
        assert_eq!(read(&buffer[..FIXED_SIZE - 1]), error);
        assert_eq!(read(&[]), error);
    }

    #[test]
    fn name_outside_the_list_is_an_error() {
        let name = utf16("a.exe");
        let error = Err(ParseError::NameOutside { offset: 0 });
        for pointer in [0, BASE as u64 - 2, (BASE + FIXED_SIZE + 8) as u64, u64::MAX] {
            let mut buffer = list(&[&name]);
            put(&mut buffer, IMAGE_NAME_BUFFER, pointer);
            assert_eq!(read(&buffer), error, "{pointer:#x}");
        }
        assert_eq!(read(&list(&[&name[..3]])), error, "odd length");
    }

    #[test]
    fn empty_name_needs_no_pointer() {
        let mut buffer = list(&[&[]]);
        put(&mut buffer, IMAGE_NAME_BUFFER, 0);
        assert_eq!(read(&buffer).unwrap()[0].name_utf16, []);
    }

    #[test]
    fn longest_name_is_read_whole() {
        let name = utf16(&"x".repeat(32_767));
        assert_eq!(read(&list(&[&name])).unwrap()[0].name_utf16, name);
    }

    #[test]
    fn suspended_means_every_thread() {
        let threads = |states: &[(u32, u32)]| {
            let mut entry = vec![0; FIXED_SIZE + states.len() * THREAD_SIZE];
            entry[NUMBER_OF_THREADS] = states.len() as u8;
            for (thread, (state, reason)) in states.iter().enumerate() {
                let start = FIXED_SIZE + thread * THREAD_SIZE;
                let state = u64::from(*reason) << 32 | u64::from(*state);
                put(&mut entry, start + THREAD_STATE, state);
            }
            read(&entry).unwrap()[0].is_suspended()
        };
        assert!(threads(&[(5, 5), (5, 5)]));
        assert!(!threads(&[(5, 5), (5, 6)]), "one waits for something else");
        assert!(!threads(&[(2, 5)]), "runs");
        assert!(!threads(&[]));
    }

    #[test]
    fn lone_surrogate_is_kept() {
        let name = 0xD800u16.to_le_bytes();
        assert_eq!(read(&list(&[&name])).unwrap()[0].name_utf16, name);
    }
}
