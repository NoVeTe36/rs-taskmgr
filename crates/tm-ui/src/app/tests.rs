use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use gpui::{Entity, Modifiers, MouseButton, ScrollStrategy, TestAppContext, VisualTestContext};
use tm_collector::{
    Closing, ControlError, Details, DetailsError, ElevateError, Icon, IconSource, Left, Priority,
    SourceError, StartupError, StartupKey, SystemSource,
};
use tm_core::{
    Column, DiskRate, DiskRow, ProcessKey, RawProcess, RawSample, Series, Snapshot, Switch,
    SystemRow,
};

use super::*;
use crate::actions::State;
use crate::table::{Item, Layout};

mod look;
mod startup;

const PATIENCE: Duration = Duration::from_secs(10);
/// Time enough for a sample that must not come.
const QUIET: Duration = Duration::from_millis(300);
const FAST: Pace = Pace::Every(Duration::from_millis(10));

/// What the source of a test finds from now on.
#[derive(Clone, Default)]
struct World {
    /// While a test holds this lock, the source hangs.
    processes: Arc<Mutex<Vec<RawProcess>>>,
    failure: Arc<Mutex<Option<SourceError>>>,
    samples: Arc<AtomicU32>,
}

impl World {
    fn set(&self, processes: Vec<RawProcess>) {
        *self.processes.lock().unwrap() = processes;
    }

    fn fail(&self, failure: SourceError) {
        *self.failure.lock().unwrap() = Some(failure);
    }

    fn samples(&self) -> u32 {
        self.samples.load(Ordering::Relaxed)
    }

    fn open(&self) -> OpenSource {
        let source = FakeSource {
            world: self.clone(),
            started: Instant::now(),
        };
        Box::new(|| Ok(Box::new(source)))
    }
}

struct FakeSource {
    world: World,
    started: Instant,
}

impl SystemSource for FakeSource {
    fn sample(&mut self, sample: &mut RawSample) -> Result<(), SourceError> {
        self.world.samples.fetch_add(1, Ordering::Relaxed);
        if let Some(failure) = self.world.failure.lock().unwrap().clone() {
            // Not a panic, which would show up in the output of the test.
            return Err(failure);
        }
        *sample = RawSample {
            at: self.started.elapsed(),
            processes: self.world.processes.lock().unwrap().clone(),
            ..RawSample::default()
        };
        Ok(())
    }
}

fn process(pid: u32, parent_pid: u32, name: &str, working_set: u64) -> RawProcess {
    RawProcess {
        key: ProcessKey {
            pid,
            created: pid.into(),
        },
        parent_pid,
        name: OsStr::new(name).into(),
        image_path: None,
        session: 1,
        cpu_time: 0,
        working_set,
        private_bytes: 0,
        read_bytes: 0,
        write_bytes: 0,
    }
}

fn item_key(pid: u32) -> ProcessKey {
    ProcessKey {
        pid,
        created: pid.into(),
    }
}

fn key(pid: u32) -> Item {
    Item::Process(item_key(pid))
}

/// Knows one command line, or the error that a test has chosen.
#[derive(Default)]
struct FakeDetails {
    asked: Mutex<Vec<u32>>,
    failure: Mutex<Option<DetailsError>>,
}

impl ProcessDetails for FakeDetails {
    fn details(&self, key: ProcessKey) -> Result<Details, DetailsError> {
        self.asked.lock().unwrap().push(key.pid);
        match self.failure.lock().unwrap().clone() {
            Some(failure) => Err(failure),
            None => Ok(Details {
                command_line: format!("run\n{}", key.pid).into(),
                is_32_bit: true,
            }),
        }
    }
}

/// Remembers what it was told to do, and does it to nobody.
#[derive(Default)]
struct FakeControl {
    calls: Mutex<Vec<(&'static str, u32)>>,
    ended: Mutex<HashSet<u32>>,
    /// Do not close when asked.
    stubborn: Mutex<HashSet<u32>>,
    without_window: Mutex<HashSet<u32>>,
    refusals: Mutex<HashMap<u32, ControlError>>,
    /// While a test holds this lock, every action hangs.
    hang: Mutex<()>,
}

impl FakeControl {
    fn called(&self, what: &'static str, key: ProcessKey) -> Result<(), ControlError> {
        assert_eq!(key, item_key(key.pid), "another process with this id");
        self.calls.lock().unwrap().push((what, key.pid));
        drop(self.hang.lock().unwrap());
        match self.refusals.lock().unwrap().get(&key.pid) {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    fn calls(&self) -> Vec<(&'static str, u32)> {
        self.calls.lock().unwrap().clone()
    }
}

impl ProcessControl for FakeControl {
    fn close(&self, key: ProcessKey) -> Result<Closing, ControlError> {
        self.called("close", key)?;
        if self.without_window.lock().unwrap().contains(&key.pid) {
            return Ok(Closing::NoWindow);
        }
        if !self.stubborn.lock().unwrap().contains(&key.pid) {
            self.ended.lock().unwrap().insert(key.pid);
        }
        Ok(Closing::Asked)
    }

    fn terminate(&self, key: ProcessKey) -> Result<(), ControlError> {
        self.called("terminate", key)
    }

    fn terminate_tree(&self, root: ProcessKey, spared: &[u32]) -> Vec<Left> {
        assert_eq!(spared, [std::process::id()]);
        let error = self.called("terminate tree", root).err();
        error
            .map(|error| Left { key: root, error })
            .into_iter()
            .collect()
    }

    fn is_running(&self, key: ProcessKey) -> bool {
        !self.ended.lock().unwrap().contains(&key.pid)
    }

    fn can_suspend(&self) -> bool {
        true
    }

    fn suspend(&self, key: ProcessKey) -> Result<(), ControlError> {
        self.called("suspend", key)
    }

    fn resume(&self, key: ProcessKey) -> Result<(), ControlError> {
        self.called("resume", key)
    }

    fn priority(&self, _: ProcessKey) -> Result<Option<Priority>, ControlError> {
        Ok(Some(Priority::BelowNormal))
    }

    fn set_priority(&self, key: ProcessKey, priority: Priority) -> Result<(), ControlError> {
        assert_eq!(priority, Priority::High);
        self.called("prioritise", key)
    }
}

/// Has the same picture for every program.
struct FakeIcons {
    asked: Arc<Mutex<Vec<String>>>,
    /// While a test holds this lock, reading hangs.
    hang: Arc<Mutex<()>>,
}

impl IconSource for FakeIcons {
    fn icon(&mut self, path: &OsStr) -> Option<Icon> {
        let path = path.to_string_lossy().into_owned();
        self.asked.lock().unwrap().push(path);
        drop(self.hang.lock().unwrap());
        Some(Icon {
            size: 1,
            bgra: vec![255; 4],
        })
    }
}

/// Stands for Windows' question about administrator rights.
struct FakeWindows {
    /// While a test holds this lock, the user has not answered.
    answer: Mutex<Result<(), ElevateError>>,
    asked: Mutex<Vec<Page>>,
}

impl Default for FakeWindows {
    fn default() -> Self {
        Self {
            answer: Mutex::new(Ok(())),
            asked: Mutex::default(),
        }
    }
}

impl FakeWindows {
    fn elevate(self: &Arc<Self>) -> Elevate {
        let this = self.clone();
        Arc::new(move |page| {
            let answer = this.answer.lock().unwrap().clone();
            this.asked.lock().unwrap().push(page);
            answer
        })
    }

    /// The pages of the windows that it was asked for.
    fn asked(&self) -> Vec<Page> {
        self.asked.lock().unwrap().clone()
    }
}

struct Test<'a> {
    world: World,
    details: Arc<FakeDetails>,
    control: Arc<FakeControl>,
    icons_asked: Arc<Mutex<Vec<String>>>,
    icons_hang: Arc<Mutex<()>>,
    startup: Arc<startup::FakeStartup>,
    windows: Arc<FakeWindows>,
    /// Files that were shown in their folder.
    located: Arc<Mutex<Vec<String>>>,
    /// GPUI's test scheduler panics when another thread wakes it. So the wakes of the collector
    /// stop here, and [`Self::wait_until`] passes them on.
    wakes: Receiver<()>,
    passed_on: async_channel::Sender<()>,
    view: Entity<TaskManager>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Test<'a> {
    /// A window with these processes, one line each, the largest working set first.
    fn new(processes: Vec<RawProcess>, cx: &'a mut TestAppContext) -> Self {
        cx.update(bind_keys);
        // Each action has a thread of its own, which wakes the window.
        cx.executor().allow_parking();
        let world = World::default();
        world.set(processes);
        let Feed { collector, wakes } = Feed::start(world.open(), FAST).unwrap();
        let details = Arc::new(FakeDetails::default());
        let known = details.clone();
        let control = Arc::new(FakeControl::default());
        let controlling = control.clone();
        let (icons_asked, icons_hang) = (Arc::default(), Arc::default());
        let source = FakeIcons {
            asked: Arc::clone(&icons_asked),
            hang: Arc::clone(&icons_hang),
        };
        let icons = Icons::start(Box::new(|| Some(Box::new(source)))).unwrap();
        let located = Arc::new(Mutex::new(Vec::new()));
        let files = located.clone();
        let locate: Locate = Arc::new(move |path| {
            files.lock().unwrap().push(path.to_string_lossy().into());
            Ok(())
        });
        let (passed_on, received) = async_channel::bounded(1);
        let feed = Feed {
            collector,
            wakes: received,
        };
        let startup = Arc::new(startup::FakeStartup::default());
        let windows = Arc::new(FakeWindows::default());
        let platform = Platform {
            details: known,
            control: controlling,
            locate,
            startup: startup.clone(),
            open_startup_settings: startup.open_settings(),
            elevate: Some(windows.elevate()),
        };
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut view = TaskManager::new(feed, icons, platform, window, cx);
            view.table.set_layout(Layout::Flat);
            view.table.sort_by(Column::WorkingSet);
            view
        });
        let mut test = Self {
            world,
            details,
            control,
            icons_asked,
            icons_hang,
            startup,
            windows,
            located,
            wakes,
            passed_on,
            view,
            cx,
        };
        test.wait_until(|view| view.shown > 0);
        test
    }

    /// Lets the window work until `done`. The collector runs on a real thread, in real time.
    fn wait_until(&mut self, done: impl Fn(&TaskManager) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if self.wakes.try_recv().is_ok() {
                let _ = self.passed_on.try_send(());
            }
            self.cx.run_until_parked();
            if self.view.read_with(self.cx, |view, _| done(view)) {
                return;
            }
            assert!(Instant::now() < deadline, "nothing happened");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Changes the world, and waits until the table shows it.
    fn change(&mut self, processes: Vec<RawProcess>) {
        self.world.set(processes.clone());
        self.wait_until(|view| {
            let rows = view.table.rows();
            let is_shown = |process: &RawProcess| {
                let mut rows = rows.iter();
                rows.any(|row| (row.key, row.working_set) == (process.key, process.working_set))
            };
            rows.len() == processes.len() && processes.iter().all(is_shown)
        });
    }

    fn selected(&self) -> Option<Item> {
        self.view
            .read_with(self.cx, |view, _| view.table.selected().cloned())
    }

    fn lines(&self) -> usize {
        self.view
            .read_with(self.cx, |view, _| view.table.lines().len())
    }

    fn center(&mut self, selector: &'static str) -> gpui::Point<gpui::Pixels> {
        self.cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not on the screen"))
            .center()
    }

    /// Its buttons are on the page about the machine.
    fn set_rhythm(&mut self, selector: &'static str) {
        self.click("page-Performance");
        self.click(selector);
        self.click("page-Processes");
    }

    fn click(&mut self, selector: &'static str) {
        let position = self.center(selector);
        self.cx.simulate_click(position, Modifiers::default());
    }
}

fn three() -> Vec<RawProcess> {
    vec![
        process(1, 0, "a.exe", 3000),
        process(2, 1, "b.exe", 2000),
        process(3, 1, "c.exe", 1000),
    ]
}

fn many() -> Vec<RawProcess> {
    (1..=200)
        .map(|pid| process(pid, 0, "x.exe", u64::from(1000 - pid)))
        .collect()
}

#[gpui::test]
fn shows_new_snapshot_without_input(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    assert_eq!(test.lines(), 3);
    test.world.set(three()[..2].to_vec());
    test.wait_until(|view| view.table.lines().len() == 2);
    assert!(test.cx.debug_bounds("row-1").is_some());
    assert!(test.cx.debug_bounds("row-2").is_none());
}

#[test]
fn burst_of_snapshots_leaves_one_wake() {
    let world = World::default();
    let feed = Feed::start(world.open(), FAST).unwrap();
    let deadline = Instant::now() + PATIENCE;
    while feed.collector.latest().is_none_or(|latest| latest.seq < 10) {
        assert!(Instant::now() < deadline, "no snapshots");
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(feed.wakes.len(), 1);
}

#[gpui::test]
fn press_selects_the_process_under_the_pointer(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let position = test.center("row-0");
    let none = Modifiers::default();
    test.cx
        .simulate_mouse_down(position, MouseButton::Left, none);
    let mut turned = three();
    turned[0].working_set = 1;
    test.change(turned);
    test.cx.simulate_mouse_up(position, MouseButton::Left, none);
    assert_eq!(test.selected(), Some(key(1)));
    test.view.read_with(test.cx, |view, _| {
        assert_eq!(view.table.selected_line(), Some(2));
    });
}

#[gpui::test]
fn arrow_keys_move_the_selection(cx: &mut TestAppContext) {
    let test = Test::new(three(), cx);
    for (keys, pid) in [
        ("down", 1),
        ("down", 2),
        ("end", 3),
        ("up", 2),
        ("home", 1),
        ("pagedown", 3),
        ("pageup", 1),
    ] {
        test.cx.simulate_keystrokes(keys);
        assert_eq!(test.selected(), Some(key(pid)), "{keys}");
    }
    test.view
        .update(test.cx, |view, _| view.table.set_layout(Layout::Tree));
    test.cx.simulate_keystrokes("left");
    assert_eq!(test.lines(), 1);
    test.cx.simulate_keystrokes("right");
    assert_eq!(test.lines(), 3);
}

#[gpui::test]
fn page_keys_move_by_what_fits(cx: &mut TestAppContext) {
    let test = Test::new(many(), cx);
    test.cx.simulate_keystrokes("home pagedown");
    let line = test
        .view
        .read_with(test.cx, |view, _| view.table.selected_line());
    assert!(
        line.is_some_and(|line| (5..100).contains(&line)),
        "{line:?}"
    );
    test.cx.simulate_keystrokes("end");
    assert!(test.cx.debug_bounds("row-199").is_some(), "not scrolled");
    assert!(test.cx.debug_bounds("row-0").is_none());
}

#[gpui::test]
fn header_click_sorts(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("header-PrivateBytes");
    let sort = |test: &Test| test.view.read_with(test.cx, |view, _| view.table.sort());
    assert_eq!(sort(&test).column, Column::PrivateBytes);
    assert!(sort(&test).descending);
    test.click("header-PrivateBytes");
    assert!(!sort(&test).descending);
}

fn is_focused(test: &mut Test, handle: impl Fn(&TaskManager, &App) -> FocusHandle) -> bool {
    let view = test.view.clone();
    test.cx
        .update(|window, cx| handle(view.read(cx), cx).is_focused(window))
}

#[gpui::test]
fn typing_filters_at_once(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.cx.simulate_keystrokes("ctrl-f");
    assert!(is_focused(&mut test, |view, cx| view
        .filter
        .focus_handle(cx)));
    test.cx.simulate_input("B.e");
    assert_eq!(test.lines(), 1);
    test.cx.simulate_keystrokes("down down");
    assert_eq!(test.selected(), Some(key(2)));
}

#[gpui::test]
fn escape_clears_then_leaves(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("b");
    test.cx.simulate_keystrokes("escape");
    assert_eq!(test.lines(), 3);
    assert!(is_focused(&mut test, |view, cx| view
        .filter
        .focus_handle(cx)));
    test.cx.simulate_keystrokes("escape");
    assert!(is_focused(&mut test, |view, _| view.list_focus.clone()));
}

#[gpui::test]
fn layout_buttons_switch_views(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("c.");
    for (button, layout, lines) in [
        ("layout-Tree", Layout::Tree, 2),
        ("layout-Apps", Layout::Apps, 1),
        ("layout-Flat", Layout::Flat, 1),
    ] {
        test.click(button);
        let view = test.view.read_with(test.cx, |view, cx| {
            (view.table.layout(), view.filter.read(cx).text())
        });
        assert_eq!(view, (layout, "c.".into()));
        assert_eq!(test.lines(), lines, "{button}");
    }
}

#[gpui::test]
fn tab_and_enter_reach_a_button(cx: &mut TestAppContext) {
    let test = Test::new(three(), cx);
    test.cx.simulate_keystrokes("ctrl-f tab tab enter");
    // Buttons act on the release.
    test.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    let layout = test.view.read_with(test.cx, |view, _| view.table.layout());
    assert_eq!(layout, Layout::Tree);
}

#[gpui::test]
fn nothing_found_says_so(cx: &mut TestAppContext) {
    let test = Test::new(three(), cx);
    assert!(test.cx.debug_bounds("no-match").is_none());
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("zzz");
    assert!(test.cx.debug_bounds("no-match").is_some());
}

#[gpui::test]
fn minimising_pauses_sampling(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.cx.simulate_visibility_change(WindowVisibility::Hidden);
    test.cx.run_until_parked();
    // The sample in progress may still finish.
    thread::sleep(Duration::from_millis(100));
    let before = test.world.samples();
    thread::sleep(QUIET);
    assert_eq!(test.world.samples(), before);

    test.world.set(three()[..1].to_vec());
    let shown = Instant::now();
    test.cx
        .simulate_visibility_change(WindowVisibility::Visible);
    test.wait_until(|view| view.table.lines().len() == 1);
    assert!(shown.elapsed() < Duration::from_secs(1));
}

#[gpui::test]
fn restoring_keeps_a_chosen_pause(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.set_rhythm("rhythm-Paused");
    test.cx.simulate_visibility_change(WindowVisibility::Hidden);
    test.cx
        .simulate_visibility_change(WindowVisibility::Visible);
    test.cx.run_until_parked();
    thread::sleep(Duration::from_millis(100));
    let before = test.world.samples();
    thread::sleep(QUIET);
    assert_eq!(test.world.samples(), before);
    test.set_rhythm("rhythm-Second");
    thread::sleep(QUIET);
    assert!(test.world.samples() > before);
}

fn stale(test: &Test) -> Option<u64> {
    test.view.read_with(test.cx, |view, _| view.stale)
}

fn advance(test: &mut Test, time: Duration) {
    test.cx.executor().advance_clock(time);
    test.cx.run_until_parked();
}

#[gpui::test]
fn says_how_old_the_numbers_are(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let processes = test.world.processes.clone();
    let hang = processes.lock().unwrap();
    advance(&mut test, Duration::from_millis(5900));
    assert_eq!(stale(&test), None);
    advance(&mut test, Duration::from_millis(100));
    assert_eq!(stale(&test), Some(6));
    advance(&mut test, Duration::from_secs(1));
    assert_eq!(stale(&test), Some(7));
    assert!(test.cx.debug_bounds("warning").is_some());

    test.set_rhythm("rhythm-Paused");
    advance(&mut test, Duration::from_secs(60));
    assert_eq!(stale(&test), None);
    assert!(test.cx.debug_bounds("warning").is_none());
    drop(hang);
}

#[gpui::test]
fn age_goes_on_while_the_window_is_hidden(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let processes = test.world.processes.clone();
    let hang = processes.lock().unwrap();
    advance(&mut test, Duration::from_secs(300));
    assert_eq!(stale(&test), Some(300));
    test.cx.simulate_visibility_change(WindowVisibility::Hidden);
    advance(&mut test, Duration::from_secs(60));
    test.cx
        .simulate_visibility_change(WindowVisibility::Visible);
    test.cx.run_until_parked();
    assert_eq!(stale(&test), Some(360));

    test.set_rhythm("rhythm-Paused");
    advance(&mut test, Duration::from_secs(40));
    assert_eq!(stale(&test), None);
    // After a pause, the source gets as long as after any other snapshot.
    test.set_rhythm("rhythm-Second");
    advance(&mut test, Duration::from_secs(2));
    assert_eq!(stale(&test), None);
    advance(&mut test, Duration::from_secs(1));
    assert_eq!(stale(&test), Some(403));
    drop(hang);
}

#[gpui::test]
fn a_new_snapshot_is_not_old(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let processes = test.world.processes.clone();
    let hang = processes.lock().unwrap();
    advance(&mut test, Duration::from_secs(6));
    assert_eq!(stale(&test), Some(6));
    drop(hang);
    test.wait_until(|view| view.stale.is_none());
}

#[gpui::test]
fn table_works_while_the_source_hangs(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let processes = test.world.processes.clone();
    let hang = processes.lock().unwrap();
    test.click("header-Name");
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("exe");
    test.cx.simulate_keystrokes("down down");
    assert_eq!(test.selected(), Some(key(1)));
    drop(hang);
}

#[gpui::test]
fn unsupported_windows_replaces_the_table(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.world.fail(SourceError::Unsupported {
        reason: "test".into(),
    });
    test.wait_until(|view| view.problem.is_some());
    assert!(test.cx.debug_bounds("message").is_some());
    assert!(test.cx.debug_bounds("row-0").is_none());
}

#[gpui::test]
fn other_errors_keep_the_last_numbers(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.world.fail(SourceError::Windows {
        call: "Test",
        code: 5,
    });
    test.wait_until(|view| view.problem.is_some());
    assert!(test.cx.debug_bounds("warning").is_some());
    assert!(test.cx.debug_bounds("row-0").is_some());
    test.world.failure.lock().unwrap().take();
    test.wait_until(|view| view.problem.is_none());
    assert!(test.cx.debug_bounds("warning").is_none());
}

fn command_line(test: &Test) -> Option<String> {
    test.view.read_with(test.cx, |view, _| {
        view.answer.as_ref()?.command_line.clone()
    })
}

#[gpui::test(iterations = 20)]
fn late_details_of_another_process_are_dropped(cx: &mut TestAppContext) {
    let test = Test::new(three(), cx);
    test.view.update(test.cx, |view, cx| {
        for pid in [1, 2] {
            view.table.select(Some(key(pid)));
            view.read_details(cx);
        }
    });
    test.cx.run_until_parked();
    assert_eq!(command_line(&test).as_deref(), Some("run\u{fffd}2"));
}

#[gpui::test]
fn details_are_read_once_per_selection(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-0");
    let first = test.view.read_with(test.cx, |view, _| view.shown);
    test.wait_until(|view| view.shown > first + 10);
    let asked = test.details.asked.lock().unwrap().len();
    assert_eq!(asked, 1);
}

#[gpui::test]
fn says_why_details_are_missing(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    for (line, failure, text) in [
        (
            "row-0",
            DetailsError::NeedsAdministrator,
            "Cần quyền Administrator",
        ),
        ("row-1", DetailsError::Protected, "Được Windows bảo vệ"),
        ("row-2", DetailsError::Gone, "Tiến trình đã thoát"),
    ] {
        *test.details.failure.lock().unwrap() = Some(failure);
        test.click(line);
        assert_eq!(command_line(&test).as_deref(), Some(text));
    }
}

#[gpui::test]
fn nothing_is_read_about_an_unselected_process(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-0");
    test.world.set(three()[1..].to_vec());
    test.wait_until(|view| view.table.lines().len() == 2);
    assert_eq!(command_line(&test), None);
    assert_eq!(test.details.asked.lock().unwrap().len(), 1);
}

#[gpui::test]
fn arrow_closes_a_line_without_selecting_it(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.view.update(test.cx, |view, cx| {
        view.table.set_layout(Layout::Tree);
        cx.notify();
    });
    test.click("arrow-0");
    assert_eq!(test.lines(), 1);
    assert_eq!(test.selected(), None);
}

#[gpui::test]
fn dragging_the_thumb_scrolls(cx: &mut TestAppContext) {
    let mut test = Test::new(many(), cx);
    // The thumb needs the height of the list, known after the first frame.
    test.cx.update(|window, _| window.refresh());
    let start = test.center("thumb");
    let end = start + gpui::point(px(0.0), px(5000.0));
    let none = Modifiers::default();
    test.cx.simulate_mouse_down(start, MouseButton::Left, none);
    test.cx.simulate_mouse_move(end, MouseButton::Left, none);
    test.cx.simulate_mouse_up(end, MouseButton::Left, none);
    assert!(test.cx.debug_bounds("row-199").is_some());
    assert_eq!(test.selected(), None);
}

#[gpui::test]
fn snapshots_do_not_scroll_the_list(cx: &mut TestAppContext) {
    let mut test = Test::new(many(), cx);
    test.cx.simulate_keystrokes("down");
    test.view.update(test.cx, |view, cx| {
        view.scroll.scroll_to_item(150, ScrollStrategy::Top);
        cx.notify();
    });
    let mut changed = many();
    changed[0].working_set = 1;
    test.change(changed);
    assert!(test.cx.debug_bounds("row-150").is_some());
    assert_eq!(test.selected(), Some(key(1)));
}

/// Lets time pass for the window, and real time for the threads of actions.
fn pass(test: &mut Test, time: Duration) {
    let step = Duration::from_millis(500);
    let mut left = time;
    while !left.is_zero() {
        advance(test, step.min(left));
        left = left.saturating_sub(step);
        thread::sleep(Duration::from_millis(30));
        test.cx.run_until_parked();
    }
}

/// Lets time pass until `done`, however long the threads of actions take.
fn pass_until(test: &mut Test, done: impl Fn(&TaskManager) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !test.view.read_with(test.cx, |view, _| done(view)) {
        assert!(Instant::now() < deadline, "nothing happened");
        pass(test, Duration::from_millis(100));
    }
}

fn state(view: &TaskManager) -> Option<&State> {
    view.action.as_ref().map(|action| &action.state)
}

fn answer(test: &mut Test, keys: &'static str) {
    test.cx.simulate_keystrokes(keys);
    let last = keys.split(' ').next_back().unwrap();
    test.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse(last).unwrap(),
    });
}

/// An app of three processes and one of one, with a line each.
fn apps(test: &mut Test) {
    test.view.update(test.cx, |view, cx| {
        view.table.set_layout(Layout::Apps);
        cx.notify();
    });
    test.change(vec![
        process(1, 0, "web.exe", 3001),
        process(2, 1, "web.exe", 2000),
        process(3, 1, "web.exe", 1000),
        process(5, 1, "tool.exe", 10),
    ]);
}

#[gpui::test]
fn delete_closes_the_selected_app(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    apps(&mut test);
    test.click("row-0");
    test.cx.simulate_keystrokes("delete");
    assert!(test.cx.debug_bounds("question").is_none());
    test.wait_until(|view| state(view) == Some(&State::Running));
    pass_until(&mut test, |view| state(view) == Some(&State::Done));
    assert_eq!(
        test.control.calls(),
        [("close", 1), ("close", 2), ("close", 3)]
    );
    // The good news goes away by itself.
    pass(&mut test, Duration::from_secs(4));
    assert!(test.cx.debug_bounds("action").is_none());
}

#[gpui::test]
fn delete_in_the_filter_only_edits(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-0");
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("exe");
    test.cx.simulate_keystrokes("home delete shift-delete");
    test.wait_until(|view| view.action.is_none());
    let text = test
        .view
        .read_with(test.cx, |view, cx| view.filter.read(cx).text());
    assert_eq!(text, "xe");
    assert_eq!(test.control.calls(), []);
}

#[gpui::test]
fn confirmed_targets_do_not_change(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-0");
    test.cx.simulate_keystrokes("shift-delete");
    // Another process takes the place of the first one, and its id.
    let mut turned = three();
    turned[0].working_set = 1;
    turned[1].working_set = 9000;
    test.change(turned);
    assert_eq!(test.control.calls(), []);
    answer(&mut test, "enter");
    test.wait_until(|view| state(view) == Some(&State::Done));
    assert_eq!(test.control.calls(), [("terminate", 1)]);
}

#[gpui::test]
fn escape_cancels_the_question(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    for no in ["escape", "tab enter", "right enter"] {
        test.click("row-0");
        test.cx.simulate_keystrokes("shift-delete");
        assert!(test.cx.debug_bounds("question").is_some());
        answer(&mut test, no);
        assert!(test.cx.debug_bounds("question").is_none(), "{no}");
        assert!(is_focused(&mut test, |view, _| view.list_focus.clone()));
    }
    assert_eq!(test.control.calls(), []);
}

#[gpui::test]
fn question_keeps_keys_from_the_list(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-0");
    test.cx
        .simulate_keystrokes("shift-delete down delete ctrl-f");
    assert!(test.cx.debug_bounds("question").is_some());
    assert_eq!(test.selected(), Some(key(1)));
    assert!(is_focused(&mut test, |view, _| view.question.yes.clone()));
}

#[gpui::test]
fn held_enter_does_not_answer(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-0");
    test.cx.simulate_keystrokes("shift-delete");
    test.cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
        is_held: true,
        prefer_character_input: false,
    });
    test.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    assert!(test.cx.debug_bounds("question").is_some());
}

#[gpui::test]
fn asks_to_force_after_three_seconds(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    apps(&mut test);
    test.control.stubborn.lock().unwrap().extend([2, 3]);
    test.click("row-0");
    test.cx.simulate_keystrokes("delete");
    thread::sleep(Duration::from_millis(100));
    pass(&mut test, Duration::from_millis(2500));
    assert!(test.cx.debug_bounds("force").is_none());
    pass_until(&mut test, |view| state(view) == Some(&State::StillOpen));
    test.click("force");
    answer(&mut test, "enter");
    test.wait_until(|view| state(view) == Some(&State::Done));
    // Only those that are left.
    assert_eq!(
        test.control.calls()[3..],
        [("terminate", 2), ("terminate", 3)]
    );
}

#[gpui::test]
fn without_a_window_the_question_is_to_end_it(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.control.without_window.lock().unwrap().insert(1);
    test.click("row-0");
    test.cx.simulate_keystrokes("delete");
    test.wait_until(|view| state(view) == Some(&State::Asking));
    answer(&mut test, "enter");
    test.wait_until(|view| state(view) == Some(&State::Done));
    assert_eq!(test.control.calls(), [("close", 1), ("terminate", 1)]);
}

#[gpui::test]
fn table_works_while_an_action_hangs(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let control = test.control.clone();
    let hang = control.hang.lock().unwrap();
    test.click("row-0");
    test.cx.simulate_keystrokes("delete");
    test.wait_until(|_| !control.calls().is_empty());
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("c.");
    assert_eq!(test.lines(), 1);
    test.cx.simulate_keystrokes("down down");
    assert_eq!(test.selected(), Some(key(3)));
    // Another action does not wait for the first one.
    test.cx.simulate_keystrokes("delete");
    test.wait_until(|_| control.calls().len() == 2);
    drop(hang);
}

#[gpui::test]
fn reports_what_is_left(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    apps(&mut test);
    let refusal = (2, ControlError::NeedsAdministrator);
    test.control.refusals.lock().unwrap().extend([refusal]);
    test.click("row-0");
    test.cx.simulate_keystrokes("shift-delete");
    answer(&mut test, "enter");
    test.wait_until(|view| matches!(state(view), Some(State::Failed(_))));
    assert_eq!(test.control.calls().len(), 3);
    let message = test.view.read_with(test.cx, |view, _| {
        view.action.as_ref().and_then(text::action).unwrap()
    });
    assert_eq!(
        message,
        "Buộc dừng web.exe: còn 1 trên 3 tiến trình chưa được. \
         web.exe (2): cần quyền Administrator"
    );
    test.click("dismiss");
    assert!(test.cx.debug_bounds("action").is_none());
}

#[gpui::test]
fn only_the_chosen_process_of_an_app_is_touched(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    apps(&mut test);
    test.click("arrow-0");
    test.click("row-2");
    test.cx.simulate_keystrokes("shift-delete");
    answer(&mut test, "enter");
    test.wait_until(|view| state(view) == Some(&State::Done));
    assert_eq!(test.control.calls(), [("terminate", 2)]);
}

fn right_click(test: &mut Test, selector: &'static str) {
    let position = test.center(selector);
    let none = Modifiers::default();
    test.cx
        .simulate_mouse_down(position, MouseButton::Right, none);
    test.cx
        .simulate_mouse_up(position, MouseButton::Right, none);
}

/// Presses the entry of the open menu with this name.
fn choose(test: &mut Test, name: &str) {
    let position = test.view.read_with(test.cx, |view, _| {
        let names = view.menu.as_ref().unwrap().names();
        names.iter().position(|found| *found == name)
    });
    let Some(position) = position else {
        panic!("the menu has no {name}");
    };
    let keys = vec!["down"; position + 1].join(" ");
    test.cx.simulate_keystrokes(&keys);
    test.cx.simulate_keystrokes("enter");
    test.cx.run_until_parked();
}

#[gpui::test]
fn right_click_selects_then_opens_the_menu(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-0");
    right_click(&mut test, "row-1");
    assert_eq!(test.selected(), Some(key(2)));
    let mut turned = three();
    turned[0].working_set = 1;
    test.change(turned);
    choose(&mut test, "Buộc dừng");
    // Releasing the key that chose the entry answers nothing.
    test.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    assert!(test.cx.debug_bounds("question").is_some());
    answer(&mut test, "enter");
    test.wait_until(|view| state(view) == Some(&State::Done));
    assert_eq!(test.control.calls(), [("terminate", 2)]);
}

#[gpui::test]
fn menu_entry_works_with_the_mouse(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    right_click(&mut test, "row-1");
    test.click("entry-0");
    assert!(test.cx.debug_bounds("menu").is_none());
    let control = test.control.clone();
    test.wait_until(|_| !control.calls().is_empty());
    assert_eq!(control.calls(), [("close", 2)]);
}

#[gpui::test]
fn press_beside_the_menu_only_closes_it(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    right_click(&mut test, "row-0");
    test.click("header-Name");
    assert!(test.cx.debug_bounds("menu").is_none());
    let sort = test.view.read_with(test.cx, |view, _| view.table.sort());
    assert_eq!(sort.column, Column::WorkingSet);
    assert!(is_focused(&mut test, |view, _| view.list_focus.clone()));
}

#[gpui::test]
fn keyboard_opens_the_menu(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.cx.simulate_keystrokes("shift-f10");
    assert!(
        test.cx.debug_bounds("menu").is_none(),
        "nothing is selected"
    );
    test.cx.simulate_keystrokes("down menu");
    assert!(test.cx.debug_bounds("menu").is_some());
    test.cx.simulate_keystrokes("escape");
    assert!(test.cx.debug_bounds("menu").is_none());
    assert!(is_focused(&mut test, |view, _| view.list_focus.clone()));
}

#[gpui::test]
fn tree_is_ended_from_its_root(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    right_click(&mut test, "row-0");
    choose(&mut test, "Dừng cả cây");
    let keys = test
        .view
        .read_with(test.cx, |view, _| view.action.as_ref().unwrap().keys.len());
    assert_eq!(keys, 3, "the question counts the whole tree");
    answer(&mut test, "enter");
    test.wait_until(|view| state(view) == Some(&State::Done));
    assert_eq!(test.control.calls(), [("terminate tree", 1)]);
}

#[gpui::test]
fn suspend_asks_first(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    right_click(&mut test, "row-0");
    choose(&mut test, "Tạm dừng");
    assert!(test.cx.debug_bounds("question").is_some());
    assert_eq!(test.control.calls(), []);
    answer(&mut test, "enter");
    test.wait_until(|view| state(view) == Some(&State::Done));

    right_click(&mut test, "row-0");
    choose(&mut test, "Chạy tiếp");
    assert!(test.cx.debug_bounds("question").is_none());
    test.wait_until(|view| state(view) == Some(&State::Done));
    assert_eq!(test.control.calls(), [("suspend", 1), ("resume", 1)]);
}

#[gpui::test]
fn priority_menu_marks_the_current_one(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    right_click(&mut test, "row-0");
    choose(&mut test, "Mức ưu tiên ▸");
    test.wait_until(|view| {
        let menu = view.menu.as_ref();
        menu.is_some_and(|menu| menu.marked() == ["Dưới bình thường"])
    });
    choose(&mut test, "Cao");
    test.wait_until(|view| state(view) == Some(&State::Done));
    assert_eq!(test.control.calls(), [("prioritise", 1)]);
}

#[gpui::test]
fn open_location_needs_a_path(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    right_click(&mut test, "row-0");
    let names = |test: &Test| {
        test.view
            .read_with(test.cx, |view, _| view.menu.as_ref().unwrap().names())
    };
    assert!(!names(&test).contains(&"Mở vị trí file"));
    test.cx.simulate_keystrokes("escape");

    let mut known = three();
    known[0] = process(4, 0, "d.exe", 5000);
    known[0].image_path = Some(OsStr::new(r"C:\a b\a.exe").into());
    test.change(known);
    right_click(&mut test, "row-0");
    choose(&mut test, "Mở vị trí file");
    test.wait_until(|view| state(view) == Some(&State::Done));
    assert_eq!(*test.located.lock().unwrap(), [r"C:\a b\a.exe"]);
    assert!(test.cx.debug_bounds("action").is_none());
}

#[gpui::test]
fn app_with_one_process_left_stays_selected(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    apps(&mut test);
    test.click("row-0");
    test.change(vec![
        process(2, 1, "web.exe", 2000),
        process(5, 1, "tool.exe", 10),
    ]);
    assert_eq!(test.selected(), Some(key(2)));
}

#[gpui::test]
fn no_arrow_while_a_filter_shows_every_match(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    apps(&mut test);
    assert!(test.cx.debug_bounds("arrow-0").is_some());
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("web");
    assert_eq!(test.lines(), 4);
    assert!(test.cx.debug_bounds("arrow-0").is_none());
}

#[gpui::test]
fn process_that_ended_meanwhile_is_no_problem(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.control
        .refusals
        .lock()
        .unwrap()
        .insert(1, ControlError::Gone);
    test.click("row-0");
    test.cx.simulate_keystrokes("shift-delete");
    answer(&mut test, "enter");
    test.wait_until(|view| state(view) == Some(&State::Done));
}

/// Three services of the same name, and an app of which one process is a service.
fn services(test: &mut Test) {
    apps(test);
    let service = |pid, name, working_set| RawProcess {
        session: 0,
        ..process(pid, 0, name, working_set)
    };
    test.change(vec![
        service(1, "svchost.exe", 3000),
        service(2, "svchost.exe", 2000),
        service(3, "svchost.exe", 1000),
        service(5, "driver.exe", 20),
        process(6, 5, "driver.exe", 10),
    ]);
}

#[gpui::test]
fn many_services_are_never_stopped_at_once(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    services(&mut test);
    for keys in ["delete", "shift-delete"] {
        test.click("row-0");
        test.cx.simulate_keystrokes(keys);
        assert!(test.cx.debug_bounds("question").is_none(), "{keys}");
        let refused = Some(State::ManyServices);
        let now = test.view.read_with(test.cx, |view, _| state(view).cloned());
        assert_eq!(now, refused, "{keys}");
    }
    right_click(&mut test, "row-0");
    choose(&mut test, "Tạm dừng");
    assert!(test.cx.debug_bounds("question").is_none());
    thread::sleep(QUIET);
    test.cx.run_until_parked();
    assert_eq!(test.control.calls(), []);
}

#[gpui::test]
fn tree_with_many_services_is_left_alone(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let mut tree = three();
    tree[1].session = 0;
    tree[2].session = 0;
    // What `change` waits for.
    tree[0].working_set += 1;
    test.change(tree);
    right_click(&mut test, "row-0");
    choose(&mut test, "Dừng cả cây");
    let state = test.view.read_with(test.cx, |view, _| state(view).cloned());
    assert_eq!(state, Some(State::ManyServices));
    assert_eq!(test.control.calls(), []);
}

#[gpui::test]
fn enter_does_not_stop_a_service(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    services(&mut test);
    test.click("row-1");
    test.cx.simulate_keystrokes("shift-delete");
    assert!(test.cx.debug_bounds("question").is_some());
    answer(&mut test, "enter");
    assert!(test.cx.debug_bounds("question").is_none());
    thread::sleep(QUIET);
    test.cx.run_until_parked();
    assert_eq!(test.control.calls(), []);

    test.click("row-1");
    test.cx.simulate_keystrokes("shift-delete");
    test.click("yes");
    test.wait_until(|view| state(view) == Some(&State::Done));
    assert_eq!(test.control.calls().len(), 2);
}

/// A few refusals must not look as if the others had been stopped.
#[gpui::test]
fn closing_without_windows_never_says_that_it_worked(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    apps(&mut test);
    test.control.without_window.lock().unwrap().extend([1, 2]);
    let refusal = (3, ControlError::Critical);
    test.control.refusals.lock().unwrap().extend([refusal]);
    test.click("row-0");
    test.cx.simulate_keystrokes("delete");
    test.wait_until(|view| state(view) == Some(&State::Asking));
    assert!(
        test.control
            .calls()
            .iter()
            .all(|(verb, _)| *verb == "close")
    );
}

/// Refuses to end the largest process, as Windows does without administrator rights.
fn refuse_first(test: &mut Test) {
    let refusal = (1, ControlError::NeedsAdministrator);
    test.control.refusals.lock().unwrap().extend([refusal]);
    test.click("row-0");
    test.cx.simulate_keystrokes("shift-delete");
    answer(test, "enter");
    test.wait_until(|view| matches!(state(view), Some(State::Failed(_))));
}

#[gpui::test]
fn refused_action_offers_the_whole_app_with_rights(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    refuse_first(&mut test);
    assert_eq!(test.windows.asked(), [], "only on request");
    test.click("elevate");
    let windows = test.windows.clone();
    test.wait_until(|_| !windows.asked().is_empty());
    assert_eq!(windows.asked(), [Page::Processes]);
    assert_eq!(test.control.calls(), [("terminate", 1)]);
}

#[gpui::test]
fn shield_opens_the_page_that_is_shown(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("page-Performance");
    test.click("restart-elevated");
    let windows = test.windows.clone();
    test.wait_until(|_| !windows.asked().is_empty());
    assert_eq!(windows.asked(), [Page::Performance]);
}

#[gpui::test]
fn menu_leads_to_the_rights_too(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    right_click(&mut test, "row-0");
    choose(&mut test, "Mở lại với quyền Administrator");
    let windows = test.windows.clone();
    test.wait_until(|_| !windows.asked().is_empty());
    assert_eq!(windows.asked(), [Page::Processes]);
}

#[gpui::test]
fn windows_asks_once_however_often_the_shield_is_pressed(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let windows = test.windows.clone();
    let hanging = windows.answer.lock().unwrap();
    test.click("restart-elevated");
    test.click("restart-elevated");
    assert!(test.cx.debug_bounds("restart").is_some());
    // The window goes on in the meantime.
    test.click("page-Startup");
    assert!(test.cx.debug_bounds("restart").is_some());
    drop(hanging);
    test.wait_until(|_| !windows.asked().is_empty());
    thread::sleep(QUIET);
    assert_eq!(windows.asked(), [Page::Processes]);
}

#[gpui::test]
fn saying_no_to_windows_changes_nothing(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    *test.windows.answer.lock().unwrap() = Err(ElevateError::Cancelled);
    refuse_first(&mut test);
    test.click("elevate");
    test.wait_until(|view| view.restart == Some(Restart::Cancelled));
    pass(&mut test, Duration::from_secs(4));
    assert!(test.cx.debug_bounds("restart").is_none());
    // Still says what is left, and offers it again.
    assert!(test.cx.debug_bounds("elevate").is_some());
    assert_eq!(test.control.calls(), [("terminate", 1)]);
}

#[gpui::test]
fn rights_that_cannot_be_had_are_told_on_every_page(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let error = ElevateError::Windows {
        call: "ShellExecuteExW",
        code: 5,
    };
    *test.windows.answer.lock().unwrap() = Err(error.clone());
    test.click("page-Performance");
    test.click("restart-elevated");
    let failed = Restart::Failed(error);
    test.wait_until(|view| view.restart.as_ref() == Some(&failed));
    for page in ["page-Performance", "page-Startup", "page-Processes"] {
        test.click(page);
        assert!(test.cx.debug_bounds("restart").is_some(), "{page}");
    }
    test.click("restart-dismiss");
    assert!(test.cx.debug_bounds("restart").is_none());
    assert!(is_focused(&mut test, |view, _| view.list_focus.clone()));
}

#[gpui::test]
fn window_with_rights_says_so_and_offers_none(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    assert!(test.cx.debug_bounds("is-elevated").is_none());
    test.view.update(test.cx, |view, cx| {
        view.elevate = None;
        cx.notify();
    });
    refuse_first(&mut test);
    assert!(test.cx.debug_bounds("elevate").is_none());
    assert!(test.cx.debug_bounds("restart-elevated").is_none());
    assert!(test.cx.debug_bounds("is-elevated").is_some());
}

#[gpui::test]
fn no_shield_without_a_use(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let refusal = (1, ControlError::Protected);
    test.control.refusals.lock().unwrap().extend([refusal]);
    test.click("row-0");
    test.cx.simulate_keystrokes("shift-delete");
    answer(&mut test, "enter");
    test.wait_until(|view| matches!(state(view), Some(State::Failed(_))));
    assert!(test.cx.debug_bounds("elevate").is_none());
}

/// Two apps with a path, of which one runs twice, and one process without.
fn with_paths(first: u64) -> Vec<RawProcess> {
    let at = |pid, path: &str, working_set| RawProcess {
        image_path: Some(OsStr::new(path).into()),
        ..process(pid, 0, "x.exe", working_set)
    };
    vec![
        at(11, r"C:\A\x.exe", first),
        at(12, r"c:\a\X.EXE", 900),
        at(13, r"\\far\away\x.exe", 800),
        process(14, 0, "secret.exe", 700),
    ]
}

fn icons(view: &mut TaskManager) -> usize {
    let programs = (0..view.table.lines().len()).filter_map(|line| {
        let (app, path) = view.table.program(line)?;
        Some((app.clone(), path.clone()))
    });
    let programs: Vec<_> = programs.collect();
    let shown = programs
        .iter()
        .filter_map(|(app, path)| view.icons.borrow_mut().get(app, path));
    shown.count()
}

#[gpui::test]
fn each_path_is_read_once(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.change(with_paths(5000));
    let first = test.view.read_with(test.cx, |view, _| view.shown);
    test.wait_until(|view| view.shown > first + 50);
    let asked = test.icons_asked.lock().unwrap().clone();
    assert_eq!(asked, [r"C:\A\x.exe", r"\\far\away\x.exe"]);
    let shown = test.view.update(test.cx, |view, _| icons(view));
    assert_eq!(shown, 3);
}

#[gpui::test]
fn slow_icons_do_not_stop_the_table(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let (hang, asked) = (test.icons_hang.clone(), test.icons_asked.clone());
    let hang = hang.lock().unwrap();
    test.change(with_paths(5000));
    test.wait_until(|_| asked.lock().unwrap().len() == 1);
    test.change(with_paths(6000));
    test.cx.simulate_keystrokes("down");
    assert_eq!(test.selected(), Some(key(11)));
    // The space is there before the icon, and also for a process that has none.
    let edges = |test: &mut Test| {
        ["icon-0", "icon-2", "icon-3"].map(|icon| test.cx.debug_bounds(icon).unwrap())
    };
    let before = edges(&mut test);
    assert!(before.iter().all(|icon| icon.size.width == px(16.0)));
    drop(hang);
    test.wait_until(|_| asked.lock().unwrap().len() == 2);
    pass(&mut test, Duration::from_millis(100));
    assert_eq!(edges(&mut test), before);
    let shown = test.view.update(test.cx, |view, _| icons(view));
    assert_eq!(shown, 3);
}

#[gpui::test]
fn unfinished_action_comes_back(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.control.stubborn.lock().unwrap().insert(1);
    test.click("row-0");
    test.cx.simulate_keystrokes("delete");
    let control = test.control.clone();
    test.wait_until(|_| control.calls().len() == 1);
    // A second action before the first one has given up.
    test.cx.simulate_keystrokes("down delete");
    test.wait_until(|_| control.calls().len() == 2);
    pass_until(&mut test, |view| state(view) == Some(&State::StillOpen));
    let keys = test.view.read_with(test.cx, |view, _| {
        view.action.as_ref().unwrap().keys.clone()
    });
    assert_eq!(keys, [item_key(1)]);
    // Neither does a question that is taken back lose it.
    test.cx.simulate_keystrokes("shift-delete");
    test.wait_until(|view| state(view) == Some(&State::Asking));
    answer(&mut test, "escape");
    test.wait_until(|view| state(view) == Some(&State::StillOpen));
    assert!(test.cx.debug_bounds("force").is_some());
}

#[gpui::test]
fn held_delete_asks_once(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.control.stubborn.lock().unwrap().insert(1);
    test.click("row-0");
    test.cx
        .simulate_keystrokes("delete delete delete delete delete");
    test.wait_until(|view| view.earlier.is_empty());
    pass_until(&mut test, |view| state(view) == Some(&State::StillOpen));
    assert_eq!(test.control.calls(), [("close", 1)]);
}
