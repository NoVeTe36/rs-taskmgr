//! One line per app instead of one per process.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::Arc;

use crate::snapshot::ProcessRow;
use crate::view::{Column, Filter, Sort, Value, sort_entries, sort_rows};

/// The processes that run the same file, with their totals.
#[derive(Clone, Debug, PartialEq)]
pub struct AppGroup {
    /// [`Folded::app`](crate::Folded::app) of every member. No other group has it.
    pub app: Arc<OsStr>,
    pub name: Arc<OsStr>,
    /// Positions in the rows given to [`group_by_app`], sorted like the groups. Never empty.
    pub members: Vec<usize>,
    pub cpu_percent: Option<f32>,
    pub working_set: u64,
    pub private_bytes: u64,
    pub io_per_sec: Option<u64>,
}

/// Groups rows by path, or by name if the path is unknown, whatever the case.
///
/// A group stays whole if any member matches `filter`, so that its totals stay true.
#[must_use]
pub fn group_by_app(rows: &[ProcessRow], filter: &str, sort: Sort) -> Vec<AppGroup> {
    let filter = Filter::new(filter);
    let mut by_app: HashMap<&OsStr, Vec<usize>> = HashMap::new();
    for index in sort_rows(rows, 0..rows.len(), sort) {
        by_app
            .entry(&rows[index].folded.app)
            .or_default()
            .push(index);
    }

    let mut entries = Vec::with_capacity(by_app.len());
    let mut groups = Vec::with_capacity(by_app.len());
    for members in by_app.into_values() {
        if !members.iter().any(|&index| filter.matches(&rows[index])) {
            continue;
        }
        let in_group = || members.iter().map(|&index| &rows[index]);
        // The lowest key names the group, so that neither changes with the sort order.
        let Some(oldest) = in_group().min_by_key(|row| row.key) else {
            continue;
        };
        let group = AppGroup {
            app: oldest.folded.app.clone(),
            name: oldest.name.clone(),
            cpu_percent: in_group()
                .filter_map(|row| row.cpu_percent)
                .reduce(|a, b| a + b),
            working_set: in_group().map(|row| row.working_set).sum(),
            private_bytes: in_group().map(|row| row.private_bytes).sum(),
            io_per_sec: in_group()
                .filter_map(|row| row.io_per_sec)
                .reduce(|a, b| a + b),
            members,
        };
        let value = match sort.column {
            Column::Name => Some(Value::Text(&oldest.folded.name)),
            Column::Pid => Some(Value::Number(oldest.key.pid.into())),
            Column::Cpu => group.cpu_percent.map(Value::percent),
            Column::WorkingSet => Some(Value::Number(group.working_set)),
            Column::PrivateBytes => Some(Value::Number(group.private_bytes)),
            Column::Io => group.io_per_sec.map(Value::Number),
        };
        entries.push((value, oldest.key, groups.len()));
        groups.push(Some(group));
    }
    sort_entries(entries, sort.descending)
        .into_iter()
        .filter_map(|index| groups[index].take())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;
    use crate::folded::Folded;
    use crate::sample::ProcessKey;
    use crate::view::Column;

    const BY_NAME: Sort = Sort {
        column: Column::Name,
        descending: false,
    };

    fn row(pid: u32, name: &str, path: Option<&str>) -> ProcessRow {
        ProcessRow {
            key: ProcessKey { pid, created: 1 },
            parent: None,
            name: OsStr::new(name).into(),
            image_path: path.map(|path| OsStr::new(path).into()),
            is_service: false,
            folded: Folded::new(OsStr::new(name), path.map(OsStr::new)).into(),
            cpu_percent: None,
            working_set: 10,
            private_bytes: 1,
            io_per_sec: None,
        }
    }

    #[test]
    fn same_path_different_case_is_one_app() {
        let mut rows = [
            row(1, "x.exe", Some(r"C:\A\x.exe")),
            row(2, "X.EXE", Some(r"c:\a\X.EXE")),
            row(3, "x.exe", Some(r"C:\B\x.exe")),
        ];
        rows[0].cpu_percent = Some(1.5);
        rows[1].cpu_percent = Some(2.0);
        rows[1].io_per_sec = Some(7);
        let groups = group_by_app(&rows, "", BY_NAME);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].members, [0, 1]);
        assert_eq!(groups[0].cpu_percent, Some(3.5));
        assert_eq!(groups[0].io_per_sec, Some(7));
        assert_eq!((groups[0].working_set, groups[0].private_bytes), (20, 2));
        assert_eq!(groups[1].cpu_percent, None);
    }

    #[test]
    fn group_carries_its_app() {
        let rows = [
            row(1, "x.exe", Some(r"C:\A\x.exe")),
            row(2, "X.EXE", Some(r"c:\a\X.EXE")),
        ];
        let groups = group_by_app(&rows, "", BY_NAME);
        assert_eq!(groups.len(), 1);
        assert_eq!(&*groups[0].app, r"c:\a\x.exe");
    }

    #[test]
    fn no_path_groups_by_name() {
        let rows = [
            row(1, "svchost.exe", None),
            row(2, "svchost.exe", None),
            row(3, "b", None),
        ];
        let groups = group_by_app(&rows, "", BY_NAME);
        let members: Vec<_> = groups.into_iter().map(|group| group.members).collect();
        assert_eq!(members, [vec![2], vec![0, 1]]);
    }

    #[test]
    fn groups_sort_by_their_total() {
        let rows = [row(1, "a", None), row(2, "b", None), row(3, "b", None)];
        let sort = Sort {
            column: Column::WorkingSet,
            descending: true,
        };
        let names: Vec<_> = group_by_app(&rows, "", sort)
            .into_iter()
            .map(|g| g.name)
            .collect();
        assert_eq!(names, [OsStr::new("b").into(), OsStr::new("a").into()]);
    }

    #[test]
    fn filter_keeps_whole_groups() {
        let rows = [row(71, "a", None), row(82, "a", None), row(93, "b", None)];
        let groups = group_by_app(&rows, "8", BY_NAME);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].members, [0, 1]);
    }
}
