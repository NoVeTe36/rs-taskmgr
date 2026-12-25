//! Which processes an action is about.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::sync::Arc;

use crate::sample::ProcessKey;
use crate::snapshot::ProcessRow;

const SYSTEM_PIDS: [u32; 2] = [0, 4];

/// Whether this is the idle process or the kernel, to which nothing can be done.
#[must_use]
pub fn is_system(key: ProcessKey) -> bool {
    SYSTEM_PIDS.contains(&key.pid)
}

/// What the user has pointed at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Process(ProcessKey),
    /// Every process with this [`Folded::app`](crate::Folded::app).
    App(Arc<OsStr>),
    /// The process and all that it started, directly or not.
    Tree(ProcessKey),
}

/// The running processes that `target` stands for, parents before their children.
///
/// Leaves out the idle process, the kernel and `own_pid`: the program must not end itself halfway
/// through.
#[must_use]
pub fn targets(rows: &[ProcessRow], target: &Target, own_pid: u32) -> Vec<ProcessKey> {
    let mut keys = match target {
        Target::Process(key) => rows
            .iter()
            .map(|row| row.key)
            .filter(|found| found == key)
            .collect(),
        Target::App(app) => {
            let mut keys: Vec<_> = rows
                .iter()
                .filter(|row| row.folded.app == *app)
                .map(|row| row.key)
                .collect();
            // A parent is older than its children.
            keys.sort_unstable_by_key(|key| (key.created, key.pid));
            keys
        }
        Target::Tree(root) if rows.iter().any(|row| row.key == *root) => {
            let parents = rows.iter().filter_map(|row| Some((row.key, row.parent?)));
            family(&parents.collect(), *root)
        }
        Target::Tree(_) => Vec::new(),
    };
    keys.retain(|key| key.pid != own_pid && !is_system(*key));
    keys
}

/// `root` and all that it started, directly or not, parents before their children.
///
/// `parents` is what [`find_parents`](crate::find_parents) gives.
#[must_use]
pub fn family(parents: &HashMap<ProcessKey, ProcessKey>, root: ProcessKey) -> Vec<ProcessKey> {
    let mut children: HashMap<ProcessKey, Vec<ProcessKey>> = HashMap::new();
    for (&child, &parent) in parents {
        children.entry(parent).or_default().push(child);
    }
    let mut keys = Vec::new();
    let mut waiting = VecDeque::from([root]);
    while let Some(key) = waiting.pop_front() {
        keys.push(key);
        waiting.extend(children.remove(&key).unwrap_or_default());
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Differ, RawProcess, RawSample};

    const OWN_PID: u32 = 99;

    /// Rows for `(pid, created, parent_pid, name)`.
    fn rows(processes: &[(u32, u64, u32, &str)]) -> Vec<ProcessRow> {
        let mut sample = RawSample {
            processes: processes
                .iter()
                .map(|&(pid, created, parent_pid, name)| RawProcess {
                    key: ProcessKey { pid, created },
                    parent_pid,
                    name: OsStr::new(name).into(),
                    image_path: None,
                    session: 1,
                    cpu_time: 0,
                    working_set: 0,
                    private_bytes: 0,
                    read_bytes: 0,
                    write_bytes: 0,
                })
                .collect(),
            ..RawSample::default()
        };
        Differ::new().advance(&mut sample).processes.clone()
    }

    fn pids(rows: &[ProcessRow], target: &Target) -> Vec<u32> {
        let keys = targets(rows, target, OWN_PID);
        keys.into_iter().map(|key| key.pid).collect()
    }

    fn app(name: &str) -> Target {
        Target::App(OsStr::new(name).into())
    }

    fn tree(pid: u32, created: u64) -> Target {
        Target::Tree(ProcessKey { pid, created })
    }

    #[test]
    fn process_targets_only_itself() {
        let rows = rows(&[(10, 1, 0, "a"), (12, 2, 10, "a")]);
        let key = |created| Target::Process(ProcessKey { pid: 10, created });
        assert_eq!(pids(&rows, &key(1)), [10]);
        assert!(pids(&rows, &key(7)).is_empty(), "another process by now");
    }

    #[test]
    fn app_targets_every_member() {
        let rows = rows(&[
            (12, 3, 10, "Web.exe"),
            (10, 1, 0, "web.exe"),
            (11, 2, 10, "other.exe"),
            (13, 4, 10, "web.exe"),
        ]);
        assert_eq!(pids(&rows, &app("web.exe")), [10, 12, 13]);
    }

    #[test]
    fn tree_targets_parents_first() {
        let rows = rows(&[
            (14, 5, 12, "d"),
            (12, 3, 10, "c"),
            (13, 4, 10, "b"),
            (10, 1, 0, "a"),
            (20, 6, 0, "x"),
        ]);
        let found = pids(&rows, &tree(10, 1));
        assert_eq!((found[0], found[3], found.len()), (10, 14, 4));
        assert_eq!(pids(&rows, &tree(12, 3)), [12, 14]);
        assert!(pids(&rows, &tree(12, 9)).is_empty());
    }

    #[test]
    fn never_targets_itself_or_the_system() {
        let rows = rows(&[
            (0, 0, 0, "a"),
            (4, 1, 0, "a"),
            (10, 2, 4, "a"),
            (OWN_PID, 3, 10, "a"),
            (100, 4, OWN_PID, "a"),
        ]);
        assert_eq!(pids(&rows, &app("a")), [10, 100]);
        assert_eq!(pids(&rows, &tree(4, 1)), [10, 100]);
        for (pid, created) in [(0, 0), (4, 1), (OWN_PID, 3)] {
            let target = Target::Process(ProcessKey { pid, created });
            assert!(pids(&rows, &target).is_empty(), "{pid}");
        }
    }

    #[test]
    fn reused_parent_pid_is_not_family() {
        // Process 10 is younger than its supposed child.
        let rows = rows(&[(10, 9, 0, "new"), (12, 3, 10, "old child")]);
        assert_eq!(pids(&rows, &tree(10, 9)), [10]);
    }
}
