//! Which rows to show, and in what order.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::folded::fold;
use crate::sample::ProcessKey;
use crate::snapshot::ProcessRow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Name,
    Pid,
    Cpu,
    WorkingSet,
    PrivateBytes,
    Io,
}

/// Rows without a value come last in both directions. Equal rows are ordered by their key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

/// Indices of the rows that match `filter`, in display order.
///
/// A row matches if its name contains `filter`, whatever the case, or its process id starts with
/// it. An empty filter matches everything.
#[must_use]
pub fn arrange(rows: &[ProcessRow], filter: &str, sort: Sort) -> Vec<usize> {
    let filter = Filter::new(filter);
    let matching = (0..rows.len()).filter(|&index| filter.matches(&rows[index]));
    sort_rows(rows, matching, sort)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeRow {
    /// Position in the rows given to [`arrange_tree`].
    pub index: usize,
    /// 0 for a root. Stops at `u16::MAX`.
    pub depth: u16,
    /// Has children that match the filter, shown or collapsed.
    pub has_children: bool,
}

/// Like [`arrange`], with children below their parent.
///
/// With a filter, the ancestors of a matching row stay too, and `collapsed` is ignored so that
/// every match can be seen.
#[must_use]
pub fn arrange_tree(
    rows: &[ProcessRow],
    collapsed: &HashSet<ProcessKey>,
    filter: &str,
    sort: Sort,
) -> Vec<TreeRow> {
    let positions: HashMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| (row.key, i))
        .collect();
    let parent_of = |index: usize| positions.get(&rows[index].parent?).copied();

    let filter = Filter::new(filter);
    let mut shown = vec![filter.is_empty(); rows.len()];
    if !filter.is_empty() {
        for (index, row) in rows.iter().enumerate() {
            let mut next = filter.matches(row).then_some(index);
            while let Some(index) = next.filter(|&index| !shown[index]) {
                shown[index] = true;
                next = parent_of(index);
            }
        }
    }

    // Children as linked lists: adding the sorted rows from the last to the first leaves each
    // list sorted.
    let mut first_root = None;
    let mut first_child = vec![None; rows.len()];
    let mut next_sibling = vec![None; rows.len()];
    let sorted = sort_rows(rows, (0..rows.len()).filter(|&index| shown[index]), sort);
    for &index in sorted.iter().rev() {
        let first = match parent_of(index) {
            Some(parent) => &mut first_child[parent],
            None => &mut first_root,
        };
        next_sibling[index] = first.replace(index);
    }

    // Processes can nest deeper than the thread's stack allows, so there is no recursion here.
    let mut lines = Vec::with_capacity(sorted.len());
    let mut pending: Vec<(usize, u16)> = first_root.map(|root| (root, 0)).into_iter().collect();
    while let Some((index, depth)) = pending.pop() {
        lines.push(TreeRow {
            index,
            depth,
            has_children: first_child[index].is_some(),
        });
        pending.extend(next_sibling[index].map(|sibling| (sibling, depth)));
        if !filter.is_empty() || !collapsed.contains(&rows[index].key) {
            pending.extend(first_child[index].map(|child| (child, depth.saturating_add(1))));
        }
    }
    lines
}

/// What the user typed, ready to compare.
pub(crate) struct Filter(String);

impl Filter {
    pub(crate) fn new(text: &str) -> Self {
        Self(fold(text.trim()))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn matches(&self, row: &ProcessRow) -> bool {
        self.is_empty()
            || row.folded.name.contains(&self.0)
            || (self.0.bytes().all(|byte| byte.is_ascii_digit())
                && row.key.pid.to_string().starts_with(&self.0))
    }
}

/// A cell to sort by.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Value<'a> {
    Number(u64),
    Text(&'a str),
}

impl Value<'_> {
    /// The bits of floats that are not negative are in the same order as the floats.
    pub(crate) fn percent(percent: f32) -> Self {
        Self::Number(percent.to_bits().into())
    }
}

/// Something to put in order: its value, its key for ties, and its index.
pub(crate) type Entry<'a> = (Option<Value<'a>>, ProcessKey, usize);

pub(crate) fn sort_entries(mut entries: Vec<Entry<'_>>, descending: bool) -> Vec<usize> {
    entries.sort_unstable_by(|(a, a_key, _), (b, b_key, _)| {
        let by_value = match (a, b) {
            (Some(a), Some(b)) if descending => b.cmp(a),
            (Some(a), Some(b)) => a.cmp(b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        by_value.then_with(|| a_key.cmp(b_key))
    });
    entries.into_iter().map(|(_, _, index)| index).collect()
}

pub(crate) fn sort_rows(
    rows: &[ProcessRow],
    indices: impl Iterator<Item = usize>,
    sort: Sort,
) -> Vec<usize> {
    let entries = indices
        .map(|index| {
            let row = &rows[index];
            let value = match sort.column {
                Column::Name => Some(Value::Text(&row.folded.name)),
                Column::Pid => Some(Value::Number(row.key.pid.into())),
                Column::Cpu => row.cpu_percent.map(Value::percent),
                Column::WorkingSet => Some(Value::Number(row.working_set)),
                Column::PrivateBytes => Some(Value::Number(row.private_bytes)),
                Column::Io => row.io_per_sec.map(Value::Number),
            };
            (value, row.key, index)
        })
        .collect();
    sort_entries(entries, sort.descending)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;
    use crate::folded::Folded;

    const CPU_DOWN: Sort = Sort {
        column: Column::Cpu,
        descending: true,
    };

    fn row(pid: u32, name: &str) -> ProcessRow {
        ProcessRow {
            key: ProcessKey { pid, created: 1 },
            parent: None,
            name: OsStr::new(name).into(),
            image_path: None,
            is_service: false,
            folded: Folded::new(OsStr::new(name), None).into(),
            cpu_percent: None,
            working_set: 0,
            private_bytes: 0,
            io_per_sec: None,
        }
    }

    fn child(pid: u32, parent: u32, name: &str) -> ProcessRow {
        ProcessRow {
            parent: Some(ProcessKey {
                pid: parent,
                created: 1,
            }),
            ..row(pid, name)
        }
    }

    fn pids(rows: &[ProcessRow], order: &[usize]) -> Vec<u32> {
        order.iter().map(|&index| rows[index].key.pid).collect()
    }

    fn by(column: Column) -> Sort {
        Sort {
            column,
            descending: false,
        }
    }

    #[test]
    fn filter_ignores_case_in_vietnamese() {
        let rows = [row(4, "ĐỒ HỌA.exe"), row(8, "do hoa.exe")];
        assert_eq!(arrange(&rows, "đồ", by(Column::Name)), [0]);
        assert_eq!(arrange(&rows, " Đồ ", by(Column::Name)), [0]);
        assert_eq!(arrange(&rows, "", by(Column::Name)).len(), 2);
    }

    #[test]
    fn filter_matches_decomposed_vietnamese() {
        let composed = "Ti\u{1ebf}ng.exe";
        let decomposed = "Tie\u{302}\u{301}ng.exe";
        for (name, typed) in [
            (composed, "tie\u{302}\u{301}ng"),
            (decomposed, "ti\u{1ebf}ng"),
        ] {
            let rows = [row(4, name)];
            assert_eq!(arrange(&rows, typed, by(Column::Name)), [0], "{typed:?}");
        }
    }

    #[test]
    fn number_filter_matches_pid_prefix() {
        let rows = [row(8124, "a"), row(5, "x81.exe"), row(4810, "b")];
        assert_eq!(
            pids(&rows, &arrange(&rows, "81", by(Column::Pid))),
            [5, 8124]
        );
    }

    #[test]
    fn missing_values_sort_last_both_ways() {
        let mut rows = [row(1, "a"), row(2, "b"), row(3, "c")];
        rows[1].cpu_percent = Some(5.0);
        rows[2].cpu_percent = Some(50.0);
        assert_eq!(pids(&rows, &arrange(&rows, "", CPU_DOWN)), [3, 2, 1]);
        assert_eq!(pids(&rows, &arrange(&rows, "", by(Column::Cpu))), [2, 3, 1]);
    }

    #[test]
    fn equal_values_keep_a_stable_order() {
        let mut rows = [row(9, "a"), row(3, "a"), row(7, "a")];
        for row in &mut rows {
            row.cpu_percent = Some(1.0);
        }
        assert_eq!(pids(&rows, &arrange(&rows, "", CPU_DOWN)), [3, 7, 9]);
        rows.reverse();
        assert_eq!(pids(&rows, &arrange(&rows, "", CPU_DOWN)), [3, 7, 9]);
    }

    #[test]
    fn names_sort_without_case() {
        let rows = [row(1, "beta"), row(2, "Gamma"), row(3, "Alpha")];
        assert_eq!(
            pids(&rows, &arrange(&rows, "", by(Column::Name))),
            [3, 1, 2]
        );
    }

    /// (pid, depth, has_children) of each line.
    fn tree(
        rows: &[ProcessRow],
        collapsed: &[u32],
        filter: &str,
        sort: Sort,
    ) -> Vec<(u32, u16, bool)> {
        let collapsed = collapsed
            .iter()
            .map(|&pid| ProcessKey { pid, created: 1 })
            .collect();
        arrange_tree(rows, &collapsed, filter, sort)
            .iter()
            .map(|line| (rows[line.index].key.pid, line.depth, line.has_children))
            .collect()
    }

    #[test]
    fn tree_puts_sorted_children_below_their_parent() {
        let rows = [
            child(5, 1, "e"),
            row(9, "z"),
            child(3, 1, "c"),
            row(1, "a"),
            child(4, 3, "d"),
        ];
        assert_eq!(
            tree(&rows, &[], "", by(Column::Name)),
            [
                (1, 0, true),
                (3, 1, true),
                (4, 2, false),
                (5, 1, false),
                (9, 0, false)
            ]
        );
        assert_eq!(
            tree(&rows, &[3], "", by(Column::Name)),
            [(1, 0, true), (3, 1, true), (5, 1, false), (9, 0, false)]
        );
    }

    #[test]
    fn tree_filter_keeps_ancestors() {
        let rows = [
            row(1, "shell"),
            child(2, 1, "tab"),
            child(3, 2, "needle"),
            child(4, 1, "other"),
        ];
        let expected = [(1, 0, true), (2, 1, true), (3, 2, false)];
        assert_eq!(tree(&rows, &[], "needle", by(Column::Name)), expected);
        assert_eq!(
            tree(&rows, &[1], "needle", by(Column::Name)),
            expected,
            "collapsed"
        );
    }

    #[test]
    fn row_whose_parent_is_not_listed_is_a_root() {
        assert_eq!(
            tree(&[child(2, 1, "a")], &[], "", by(Column::Pid)),
            [(2, 0, false)]
        );
    }

    #[test]
    fn deep_chain_does_not_overflow() {
        let count = u32::from(u16::MAX) + 10;
        let rows: Vec<_> = (0..count)
            .map(|pid| {
                if pid == 0 {
                    row(0, "a")
                } else {
                    child(pid, pid - 1, "a")
                }
            })
            .collect();
        let lines = arrange_tree(&rows, &HashSet::new(), "", by(Column::Pid));
        assert_eq!(lines.len(), rows.len());
        assert_eq!(lines[10_000].depth, 10_000);
        assert_eq!(lines[lines.len() - 1].depth, u16::MAX);
    }
}
