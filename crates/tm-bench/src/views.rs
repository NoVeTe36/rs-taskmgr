//! Times sorting, the tree and the groups on made-up rows, the same ones on every run.

use std::collections::HashSet;
use std::ffi::OsString;

use tm_core::{Column, Folded, ProcessKey, ProcessRow, Sort, arrange, arrange_tree, group_by_app};

use crate::timing::Timing;

const ROUNDS: usize = 200;

/// JSON with the time each view takes to arrange `count` rows. `None` for no rows.
pub fn report(count: u32) -> Option<String> {
    let rows = rows(count);
    if rows.is_empty() {
        return None;
    }
    let nothing_collapsed = HashSet::new();
    let by = |column| Sort {
        column,
        descending: true,
    };
    let timings = [
        (
            "list_by_cpu",
            Timing::of(ROUNDS, || arrange(&rows, "", by(Column::Cpu))),
        ),
        (
            "list_by_name",
            Timing::of(ROUNDS, || arrange(&rows, "", by(Column::Name))),
        ),
        (
            "list_filtered",
            Timing::of(ROUNDS, || arrange(&rows, "app 1", by(Column::Cpu))),
        ),
        (
            "tree",
            Timing::of(ROUNDS, || {
                arrange_tree(&rows, &nothing_collapsed, "", by(Column::Cpu))
            }),
        ),
        (
            "groups",
            Timing::of(ROUNDS, || group_by_app(&rows, "", by(Column::Cpu))),
        ),
    ];
    let mut json = format!("{{\n  \"rows\": {count}");
    for (name, timing) in timings {
        json += &format!(",\n  \"{name}\": {}", timing?.to_json());
    }
    Some(json + "\n}\n")
}

fn rows(count: u32) -> Vec<ProcessRow> {
    let mut random = Random(0x5EED);
    let mut rows: Vec<ProcessRow> = Vec::new();
    for number in 0..count {
        // Every tenth process is a root; the others start from an earlier one.
        let parent = (number % 10 != 0)
            .then(|| {
                rows.get(random.below(number.into()) as usize)
                    .map(|row| row.key)
            })
            .flatten();
        let app = random.below(200);
        let name = OsString::from(format!("Ứng dụng App {app}.exe"));
        let mut path = OsString::from(format!(r"C:\Program Files\Company {app}\Application\"));
        path.push(&name);
        rows.push(ProcessRow {
            key: ProcessKey {
                pid: number * 4,
                created: number.into(),
            },
            parent,
            folded: Folded::new(&name, Some(&path)).into(),
            name: name.into(),
            image_path: Some(path.into()),
            is_service: false,
            cpu_percent: Some(random.below(1000) as f32 / 10.0),
            working_set: random.below(1 << 30),
            private_bytes: random.below(1 << 30),
            io_per_sec: Some(random.below(1 << 20)),
        });
    }
    rows
}

/// Xorshift: enough to shuffle rows, and no dependency.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_the_same_every_time() {
        assert_eq!(rows(300), rows(300));
        assert_eq!(rows(300).len(), 300);
    }

    #[test]
    fn report_names_every_view() {
        let json = report(20).unwrap();
        for view in [
            "list_by_cpu",
            "list_by_name",
            "list_filtered",
            "tree",
            "groups",
        ] {
            assert!(
                json.contains(&format!("\"{view}\": {{ \"p50_ms\"")),
                "{json}"
            );
        }
        assert_eq!(report(0), None);
    }
}
