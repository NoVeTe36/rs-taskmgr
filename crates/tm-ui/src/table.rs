//! Which lines the table shows, and which one is selected. Knows nothing about windows.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::sync::Arc;

use tm_core::{
    AppGroup, Column, ProcessKey, ProcessRow, Snapshot, Sort, SystemRow, Target, arrange,
    arrange_tree, group_by_app,
};

use crate::{format, heat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// One line per app, with its processes below when open.
    Apps,
    /// Every process below the one that started it.
    Tree,
    Flat,
}

/// What a line stands for, whatever its place in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Process(ProcessKey),
    /// [`AppGroup::app`]
    App(Arc<OsStr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Process {
        /// Position in [`Snapshot::processes`].
        row: usize,
        depth: u16,
        /// Whether the children are shown. `None` without children.
        open: Option<bool>,
    },
    App {
        /// Position in the groups of the table.
        group: usize,
        open: bool,
    },
}

impl Line {
    #[must_use]
    pub fn depth(self) -> u16 {
        match self {
            Self::Process { depth, .. } => depth,
            Self::App { .. } => 0,
        }
    }

    #[must_use]
    pub fn open(self) -> Option<bool> {
        match self {
            Self::Process { open, .. } => open,
            Self::App { open, .. } => Some(open),
        }
    }
}

/// Where a key moves the selection. Pages carry their number of lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    PageUp(usize),
    PageDown(usize),
    First,
    Last,
    /// Closes the line, or goes to its parent.
    Out,
    /// Opens the line, or goes to its first child.
    In,
}

/// Of file names. Windows itself stops at 255.
const NAME_LIMIT: usize = 260;

/// What an action is about, settled when the user points at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub target: Target,
    pub name: String,
    /// The program file, if Windows tells.
    pub path: Option<Arc<OsStr>>,
}

/// What the selected line stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Process {
        key: ProcessKey,
        path: Option<Arc<OsStr>>,
    },
    App {
        path: Option<Arc<OsStr>>,
        processes: usize,
    },
}

/// The text of one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cells {
    pub name: String,
    pub pid: String,
    pub cpu: String,
    pub working_set: String,
    pub private_bytes: String,
    pub io: String,
}

#[derive(Debug)]
pub struct Table {
    snapshot: Arc<Snapshot>,
    layout: Layout,
    filter: String,
    sort: Sort,
    /// Processes whose children are hidden in the tree.
    closed: HashSet<ProcessKey>,
    /// Apps whose processes are shown.
    opened: HashSet<Arc<OsStr>>,
    groups: Vec<AppGroup>,
    lines: Vec<Line>,
    /// Always one of `lines`, with its place there.
    selected: Option<(Item, usize)>,
}

impl Default for Table {
    fn default() -> Self {
        Self::new()
    }
}

impl Table {
    #[must_use]
    pub fn new() -> Self {
        Self {
            snapshot: Arc::default(),
            layout: Layout::Apps,
            filter: String::new(),
            sort: Sort {
                column: Column::Cpu,
                descending: true,
            },
            closed: HashSet::new(),
            opened: HashSet::new(),
            groups: Vec::new(),
            lines: Vec::new(),
            selected: None,
        }
    }

    pub fn show(&mut self, snapshot: Arc<Snapshot>) {
        self.snapshot = snapshot;
        self.arrange();
    }

    /// The whole machine, at the moment of the lines.
    #[must_use]
    pub fn system(&self) -> &SystemRow {
        &self.snapshot.system
    }

    #[must_use]
    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
        self.arrange();
    }

    pub fn set_filter(&mut self, text: &str) {
        self.filter = text.trim().into();
        self.arrange();
    }

    #[must_use]
    pub fn sort(&self) -> Sort {
        self.sort
    }

    /// Sorts by `column`, or the other way round if it already is. Numbers start with the largest.
    pub fn sort_by(&mut self, column: Column) {
        let descending = if self.sort.column == column {
            !self.sort.descending
        } else {
            !matches!(column, Column::Name | Column::Pid)
        };
        self.sort = Sort { column, descending };
        self.arrange();
    }

    #[must_use]
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    #[must_use]
    pub fn cells(&self, line: usize) -> Option<Cells> {
        Some(match *self.lines.get(line)? {
            Line::Process { row, .. } => {
                let row = self.snapshot.processes.get(row)?;
                Cells {
                    name: format::shown_text(&row.name, NAME_LIMIT),
                    pid: row.key.pid.to_string(),
                    cpu: format::percent(row.cpu_percent),
                    working_set: format::bytes(row.working_set),
                    private_bytes: format::bytes(row.private_bytes),
                    io: format::rate(row.io_per_sec),
                }
            }
            Line::App { group, .. } => {
                let group = self.groups.get(group)?;
                Cells {
                    name: format!(
                        "{} ({})",
                        format::shown_text(&group.name, NAME_LIMIT),
                        group.members.len()
                    ),
                    pid: String::new(),
                    cpu: format::percent(group.cpu_percent),
                    working_set: format::bytes(group.working_set),
                    private_bytes: format::bytes(group.private_bytes),
                    io: format::rate(group.io_per_sec),
                }
            }
        })
    }

    /// How strongly the processor, both kinds of memory and the I/O of a line are coloured.
    #[must_use]
    pub fn heat(&self, line: usize) -> Option<[usize; 4]> {
        let (cpu, working_set, private_bytes, io) = match *self.lines.get(line)? {
            Line::Process { row, .. } => {
                let row = self.snapshot.processes.get(row)?;
                (
                    row.cpu_percent,
                    row.working_set,
                    row.private_bytes,
                    row.io_per_sec,
                )
            }
            Line::App { group, .. } => {
                let group = self.groups.get(group)?;
                (
                    group.cpu_percent,
                    group.working_set,
                    group.private_bytes,
                    group.io_per_sec,
                )
            }
        };
        let total = self.snapshot.system.memory.map(|memory| memory.total);
        Some([
            heat::cpu(cpu),
            heat::memory(working_set, total),
            heat::memory(private_bytes, total),
            heat::io(io),
        ])
    }

    /// Bytes per second of all processes, whatever the filter hides.
    #[must_use]
    pub fn io_per_sec(&self) -> Option<u64> {
        let rows = self.snapshot.processes.iter();
        rows.filter_map(|row| row.io_per_sec)
            .reduce(u64::saturating_add)
    }

    /// The program of a line: its folded path, and the path itself, if Windows tells.
    #[must_use]
    pub fn program(&self, line: usize) -> Option<(&Arc<OsStr>, &Arc<OsStr>)> {
        let row = match *self.lines.get(line)? {
            Line::Process { row, .. } => row,
            Line::App { group, .. } => *self.groups.get(group)?.members.first()?,
        };
        let row = self.snapshot.processes.get(row)?;
        Some((&row.folded.app, row.image_path.as_ref()?))
    }

    #[must_use]
    pub fn item(&self, line: usize) -> Option<Item> {
        Some(match *self.lines.get(line)? {
            Line::Process { row, .. } => Item::Process(self.snapshot.processes.get(row)?.key),
            Line::App { group, .. } => Item::App(self.groups.get(group)?.app.clone()),
        })
    }

    /// Selects `item` if it has a line, and nothing otherwise.
    pub fn select(&mut self, item: Option<Item>) {
        self.selected = item.and_then(|item| {
            let line = self.find(&item)?;
            Some((item, line))
        });
    }

    #[cfg(test)]
    pub fn selected(&self) -> Option<&Item> {
        self.selected.as_ref().map(|(item, _)| item)
    }

    #[must_use]
    pub fn selection(&self) -> Option<Selection> {
        Some(match *self.lines.get(self.selected_line()?)? {
            Line::Process { row, .. } => {
                let row = self.snapshot.processes.get(row)?;
                Selection::Process {
                    key: row.key,
                    path: row.image_path.clone(),
                }
            }
            Line::App { group, .. } => {
                let members = &self.groups.get(group)?.members;
                let first = self.snapshot.processes.get(*members.first()?)?;
                Selection::App {
                    path: first.image_path.clone(),
                    processes: members.len(),
                }
            }
        })
    }

    /// What an action on the selected line is about.
    #[must_use]
    pub fn subject(&self) -> Option<Subject> {
        let line = *self.lines.get(self.selected_line()?)?;
        Some(match line {
            Line::Process { row, .. } => {
                let row = self.snapshot.processes.get(row)?;
                Subject {
                    target: Target::Process(row.key),
                    name: format::shown_text(&row.name, NAME_LIMIT),
                    path: row.image_path.clone(),
                }
            }
            Line::App { group, .. } => {
                let group = self.groups.get(group)?;
                let first = self.snapshot.processes.get(*group.members.first()?)?;
                Subject {
                    target: Target::App(group.app.clone()),
                    name: format::shown_text(&group.name, NAME_LIMIT),
                    path: first.image_path.clone(),
                }
            }
        })
    }

    #[must_use]
    pub fn rows(&self) -> &[ProcessRow] {
        &self.snapshot.processes
    }

    /// Whether lines can be opened and closed. A filter shows every match anyway.
    #[must_use]
    pub fn can_fold(&self) -> bool {
        self.filter.is_empty()
    }

    #[must_use]
    pub fn selected_line(&self) -> Option<usize> {
        self.selected.as_ref().map(|(_, line)| *line)
    }

    /// Without a selection, every step but [`Step::Last`] selects the first line.
    pub fn step(&mut self, step: Step) {
        let last = self.lines.len().saturating_sub(1);
        let Some(line) = self.selected_line() else {
            let line = if step == Step::Last { last } else { 0 };
            self.select(self.item(line));
            return;
        };
        let target = match step {
            Step::Up => line.saturating_sub(1),
            Step::Down => line + 1,
            Step::PageUp(lines) => line.saturating_sub(lines),
            Step::PageDown(lines) => line.saturating_add(lines),
            Step::First => 0,
            Step::Last => last,
            Step::Out if self.set_selected_open(false) => return,
            Step::Out => self.parent(line),
            Step::In if self.set_selected_open(true) => return,
            Step::In if self.lines[line].open() == Some(true) => line + 1,
            Step::In => line,
        };
        self.select(self.item(target.min(last)));
    }

    /// Shows or hides what is below `item`. Does nothing while a filter shows every match anyway.
    pub fn set_open(&mut self, item: &Item, open: bool) {
        if !self.filter.is_empty() {
            return;
        }
        let selected = self.selected_line();
        let below = self.find(item).is_some_and(|line| {
            selected.is_some_and(|selected| line < selected && self.is_below(selected, line))
        });
        if !open && below {
            self.select(Some(item.clone()));
        }
        match item {
            Item::Process(key) if open => {
                self.closed.remove(key);
            }
            Item::Process(key) => {
                self.closed.insert(*key);
            }
            Item::App(app) if open => {
                self.opened.insert(app.clone());
            }
            Item::App(app) => {
                self.opened.remove(app);
            }
        }
        self.arrange();
    }

    /// Whether that changed anything.
    fn set_selected_open(&mut self, open: bool) -> bool {
        let Some((item, line)) = self.selected.clone() else {
            return false;
        };
        let changes = self.filter.is_empty() && self.lines[line].open() == Some(!open);
        if changes {
            self.set_open(&item, open);
        }
        changes
    }

    /// The line that `line` hangs from, or itself.
    fn parent(&self, line: usize) -> usize {
        let depth = self.lines[line].depth();
        let above = &self.lines[..line];
        above
            .iter()
            .rposition(|above| above.depth() < depth)
            .unwrap_or(line)
    }

    /// Whether `line` is somewhere below `ancestor`, which comes earlier in the list.
    fn is_below(&self, line: usize, ancestor: usize) -> bool {
        let depth = self.lines[ancestor].depth();
        self.lines[ancestor + 1..=line]
            .iter()
            .all(|between| between.depth() > depth)
    }

    fn find(&self, item: &Item) -> Option<usize> {
        self.lines.iter().position(|line| match (line, item) {
            (Line::Process { row, .. }, Item::Process(key)) => {
                self.snapshot.processes[*row].key == *key
            }
            (Line::App { group, .. }, Item::App(app)) => self.groups[*group].app == *app,
            _ => false,
        })
    }

    fn arrange(&mut self) {
        let snapshot = self.snapshot.clone();
        let rows = &snapshot.processes;
        self.lines.clear();
        self.groups.clear();
        match self.layout {
            Layout::Flat => {
                let order = arrange(rows, &self.filter, self.sort);
                self.lines
                    .extend(order.into_iter().map(|row| Line::Process {
                        row,
                        depth: 0,
                        open: None,
                    }));
            }
            Layout::Tree => {
                let tree = arrange_tree(rows, &self.closed, &self.filter, self.sort);
                self.lines.extend(tree.into_iter().map(|line| {
                    let closed =
                        self.filter.is_empty() && self.closed.contains(&rows[line.index].key);
                    Line::Process {
                        row: line.index,
                        depth: line.depth,
                        open: line.has_children.then_some(!closed),
                    }
                }));
            }
            Layout::Apps => self.arrange_apps(rows),
        }
        let selected = self.selected.take().map(|(item, _)| item);
        self.select(selected.map(|item| self.last_of_its_app(item)));
        // Opened apps are few and may come back; processes that ended never do.
        self.closed
            .retain(|key| rows.iter().any(|row| row.key == *key));
    }

    /// The process that is left of an app, if it is the only one and so has the line of the app.
    fn last_of_its_app(&self, item: Item) -> Item {
        let Item::App(app) = &item else {
            return item;
        };
        let group = self.groups.iter().find(|group| group.app == *app);
        match group.map(|group| &group.members[..]) {
            Some(&[row]) => Item::Process(self.snapshot.processes[row].key),
            _ => item,
        }
    }

    fn arrange_apps(&mut self, rows: &[ProcessRow]) {
        self.groups = group_by_app(rows, &self.filter, self.sort);
        let mut matches = vec![self.filter.is_empty(); rows.len()];
        if !self.filter.is_empty() {
            for row in arrange(rows, &self.filter, self.sort) {
                matches[row] = true;
            }
        }
        let selected = match &self.selected {
            Some((Item::Process(key), _)) => Some(*key),
            _ => None,
        };
        for (position, group) in self.groups.iter().enumerate() {
            let process = |row, depth| Line::Process {
                row,
                depth,
                open: None,
            };
            if let [row] = group.members[..] {
                self.lines.push(process(row, 0));
                continue;
            }
            // A selected process stays in sight when its app starts a second one.
            if group
                .members
                .iter()
                .any(|&row| Some(rows[row].key) == selected)
            {
                self.opened.insert(group.app.clone());
            }
            let open = !self.filter.is_empty() || self.opened.contains(&group.app);
            self.lines.push(Line::App {
                group: position,
                open,
            });
            if open {
                let shown = group.members.iter().filter(|&&row| matches[row]);
                self.lines.extend(shown.map(|&row| process(row, 1)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tm_core::Folded;

    use super::*;

    /// `parent` 0 is none. Every process of the same name is the same app.
    fn process(pid: u32, parent: u32, name: &str, cpu: f32) -> ProcessRow {
        let name = OsStr::new(name);
        ProcessRow {
            key: ProcessKey { pid, created: 1 },
            parent: (parent != 0).then_some(ProcessKey {
                pid: parent,
                created: 1,
            }),
            name: name.into(),
            image_path: None,
            is_service: false,
            folded: Folded::new(name, None).into(),
            cpu_percent: Some(cpu),
            working_set: 1 << 20,
            private_bytes: 1 << 20,
            io_per_sec: None,
        }
    }

    fn snapshot(processes: Vec<ProcessRow>) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            processes,
            ..Snapshot::default()
        })
    }

    /// shell(1) > web(2) > web(3), and tool(4).
    fn some() -> Vec<ProcessRow> {
        vec![
            process(1, 0, "shell", 1.0),
            process(2, 1, "web", 4.0),
            process(3, 2, "web", 5.0),
            process(4, 0, "tool", 3.0),
        ]
    }

    fn table(layout: Layout) -> Table {
        let mut table = Table::new();
        table.set_layout(layout);
        table.show(snapshot(some()));
        table
    }

    fn key(pid: u32) -> Item {
        Item::Process(ProcessKey { pid, created: 1 })
    }

    fn app(name: &str) -> Item {
        Item::App(OsStr::new(name).into())
    }

    fn names(table: &Table) -> Vec<String> {
        (0..table.lines().len())
            .map(|line| table.cells(line).unwrap())
            .map(|cells| format!("{} {}", cells.name, cells.pid).trim().to_owned())
            .collect()
    }

    #[test]
    fn selection_follows_the_process() {
        let mut table = table(Layout::Flat);
        table.select(Some(key(1)));
        assert_eq!(table.selected_line(), Some(3));
        let mut busy = some();
        busy[0].cpu_percent = Some(50.0);
        table.show(snapshot(busy));
        assert_eq!(table.selected(), Some(&key(1)));
        assert_eq!(table.selected_line(), Some(0));
    }

    #[test]
    fn selection_ends_with_the_process() {
        let mut table = table(Layout::Flat);
        table.select(Some(key(4)));
        let mut reused = some();
        reused[3].key.created = 2;
        table.show(snapshot(reused));
        assert_eq!(table.selected(), None);
        assert_eq!(table.selected_line(), None);
    }

    #[test]
    fn selection_ends_when_filtered_out() {
        let mut table = table(Layout::Flat);
        table.select(Some(key(4)));
        table.set_filter("web");
        assert_eq!(table.selected(), None);
    }

    #[test]
    fn closing_a_parent_selects_it() {
        let mut tree = table(Layout::Tree);
        tree.select(Some(key(3)));
        tree.set_open(&key(1), false);
        assert_eq!(tree.selected(), Some(&key(1)));

        let mut apps = table(Layout::Apps);
        apps.set_open(&app("web"), true);
        apps.select(Some(key(3)));
        apps.set_open(&app("web"), false);
        assert_eq!(apps.selected(), Some(&app("web")));
        assert_eq!(apps.lines().len(), 3);
    }

    #[test]
    fn closing_another_line_keeps_the_selection() {
        let mut tree = table(Layout::Tree);
        tree.select(Some(key(4)));
        tree.set_open(&key(1), false);
        assert_eq!(tree.selected(), Some(&key(4)));
    }

    #[test]
    fn app_with_one_process_is_a_plain_line() {
        let table = table(Layout::Apps);
        assert_eq!(names(&table), ["web (2)", "tool 4", "shell 1"]);
        assert_eq!(table.lines()[0].open(), Some(false));
        assert_eq!(table.lines()[1].open(), None);
    }

    #[test]
    fn a_second_process_keeps_the_selection() {
        let mut table = table(Layout::Apps);
        table.select(Some(key(4)));
        let mut more = some();
        more.push(process(5, 4, "tool", 0.0));
        table.show(snapshot(more));
        assert_eq!(table.selected(), Some(&key(4)));
    }

    #[test]
    fn groups_start_closed_and_tree_starts_open() {
        let mut apps = table(Layout::Apps);
        apps.set_open(&app("web"), true);
        apps.show(snapshot(some()));
        assert_eq!(
            names(&apps),
            ["web (2)", "web 3", "web 2", "tool 4", "shell 1"]
        );

        let mut tree = table(Layout::Tree);
        assert_eq!(names(&tree), ["tool 4", "shell 1", "web 2", "web 3"]);
        tree.set_open(&key(2), false);
        tree.show(snapshot(some()));
        assert_eq!(names(&tree), ["tool 4", "shell 1", "web 2"]);
        assert_eq!(tree.lines()[2].open(), Some(false));
    }

    #[test]
    fn filter_opens_matching_groups() {
        let mut table = table(Layout::Apps);
        table.set_filter(" 3 ");
        assert_eq!(names(&table), ["web (2)", "web 3"]);
        table.set_open(&app("web"), true);
        table.set_filter("");
        assert_eq!(table.lines().len(), 3, "a filter leaves what is open alone");
    }

    #[test]
    fn numbers_sort_down_first() {
        let mut table = Table::new();
        for (column, descending) in [
            (Column::Name, false),
            (Column::Pid, false),
            (Column::Cpu, true),
            (Column::WorkingSet, true),
            (Column::PrivateBytes, true),
            (Column::Io, true),
        ] {
            table.sort_by(column);
            assert_eq!(table.sort(), Sort { column, descending });
            table.sort_by(column);
            assert_eq!(table.sort().descending, !descending);
        }
    }

    #[test]
    fn step_stays_inside_the_list() {
        let mut empty = Table::new();
        let mut table = table(Layout::Flat);
        for step in [
            Step::Up,
            Step::Down,
            Step::PageUp(9),
            Step::PageDown(9),
            Step::First,
            Step::Last,
            Step::Out,
            Step::In,
        ] {
            empty.step(step);
            assert_eq!(empty.selected(), None);
            table.select(None);
            table.step(step);
            let expected = if step == Step::Last { 3 } else { 0 };
            assert_eq!(table.selected_line(), Some(expected), "{step:?}");
        }
        for (step, line) in [
            (Step::Up, 0),
            (Step::Down, 1),
            (Step::PageDown(2), 3),
            (Step::Down, 3),
            (Step::PageDown(usize::MAX), 3),
            (Step::PageUp(2), 1),
            (Step::Last, 3),
            (Step::First, 0),
        ] {
            table.step(step);
            assert_eq!(table.selected_line(), Some(line), "{step:?}");
        }
    }

    #[test]
    fn sideways_steps_walk_the_tree() {
        let mut table = table(Layout::Tree);
        table.select(Some(key(3)));
        for (step, selected, lines) in [
            (Step::In, 3, 4),
            (Step::Out, 2, 4),
            (Step::Out, 2, 3),
            (Step::Out, 1, 3),
            (Step::In, 2, 3),
            (Step::In, 2, 4),
            (Step::In, 3, 4),
        ] {
            table.step(step);
            assert_eq!(table.selected(), Some(&key(selected)), "{step:?}");
            assert_eq!(table.lines().len(), lines, "{step:?}");
        }
    }
}
