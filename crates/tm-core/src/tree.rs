//! Which process started which.

use std::collections::HashMap;

use crate::sample::{ProcessKey, RawProcess};

/// Maps each process to its parent, for those whose parent is still running.
///
/// Windows keeps only the parent's process id, which another process may have taken since. A real
/// parent is older than its child, or has the lower id if both have the same creation time. So
/// following parents always ends.
#[must_use]
pub fn find_parents(processes: &[RawProcess]) -> HashMap<ProcessKey, ProcessKey> {
    let by_pid: HashMap<_, _> = processes.iter().map(|p| (p.key.pid, p.key)).collect();
    let age = |key: ProcessKey| (key.created, key.pid);
    processes
        .iter()
        .filter_map(|process| {
            let parent = *by_pid.get(&process.parent_pid)?;
            (age(parent) < age(process.key)).then_some((process.key, parent))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    fn process(pid: u32, created: u64, parent_pid: u32) -> RawProcess {
        RawProcess {
            key: ProcessKey { pid, created },
            parent_pid,
            name: OsStr::new("a.exe").into(),
            image_path: None,
            session: 1,
            cpu_time: 0,
            working_set: 0,
            private_bytes: 0,
            read_bytes: 0,
            write_bytes: 0,
        }
    }

    #[test]
    fn older_parent_is_linked() {
        let (parent, child) = (process(4, 1, 0), process(8, 2, 4));
        let links = find_parents(&[child.clone(), parent.clone()]);
        assert_eq!(links, HashMap::from([(child.key, parent.key)]));
    }

    #[test]
    fn parent_must_be_older() {
        assert!(find_parents(&[process(4, 9, 2), process(8, 2, 4)]).is_empty());
    }

    #[test]
    fn equal_creation_time_cannot_form_a_cycle() {
        let (low, high) = (process(4, 5, 8), process(8, 5, 4));
        let links = find_parents(&[high.clone(), low.clone()]);
        assert_eq!(links, HashMap::from([(high.key, low.key)]));
    }

    #[test]
    fn process_zero_is_not_its_own_parent() {
        assert!(find_parents(&[process(0, 0, 0)]).is_empty());
    }
}
