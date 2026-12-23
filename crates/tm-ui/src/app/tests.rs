use std::ffi::OsStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use gpui::{Entity, Modifiers, MouseButton, ScrollStrategy, TestAppContext, VisualTestContext};
use tm_collector::{Details, DetailsError, SourceError, SystemSource};
use tm_core::{
    Column, DiskRate, Memory, NetworkRate, ProcessKey, RawProcess, RawSample, Snapshot, SystemRow,
};

use super::*;
use crate::table::{Item, Layout};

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
        cpu_time: 0,
        working_set,
        private_bytes: 0,
        read_bytes: 0,
        write_bytes: 0,
    }
}

fn key(pid: u32) -> Item {
    Item::Process(ProcessKey {
        pid,
        created: pid.into(),
    })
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

struct Test<'a> {
    world: World,
    details: Arc<FakeDetails>,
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
        let world = World::default();
        world.set(processes);
        let Feed { collector, wakes } = Feed::start(world.open(), FAST).unwrap();
        let details = Arc::new(FakeDetails::default());
        let known = details.clone();
        let (passed_on, received) = async_channel::bounded(1);
        let feed = Feed {
            collector,
            wakes: received,
        };
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut view = TaskManager::new(feed, known, window, cx);
            view.table.set_layout(Layout::Flat);
            view.table.sort_by(Column::WorkingSet);
            view
        });
        let mut test = Self {
            world,
            details,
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

    fn change(&mut self, processes: Vec<RawProcess>) {
        let first = processes[0].clone();
        self.world.set(processes);
        self.wait_until(|view| {
            view.collector.latest().is_some_and(|latest| {
                latest.seq == view.shown && latest.processes[0].working_set == first.working_set
            })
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
    test.cx
        .simulate_keystrokes("ctrl-f tab tab tab tab tab enter");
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
    test.click("rhythm-Paused");
    test.cx.simulate_visibility_change(WindowVisibility::Hidden);
    test.cx
        .simulate_visibility_change(WindowVisibility::Visible);
    test.cx.run_until_parked();
    thread::sleep(Duration::from_millis(100));
    let before = test.world.samples();
    thread::sleep(QUIET);
    assert_eq!(test.world.samples(), before);
    test.click("rhythm-Second");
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

    test.click("rhythm-Paused");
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

    test.click("rhythm-Paused");
    advance(&mut test, Duration::from_secs(40));
    assert_eq!(stale(&test), None);
    // After a pause, the source gets as long as after any other snapshot.
    test.click("rhythm-Second");
    advance(&mut test, Duration::from_secs(2));
    assert_eq!(stale(&test), None);
    advance(&mut test, Duration::from_secs(1));
    assert_eq!(stale(&test), Some(403));
    drop(hang);
}

#[gpui::test]
fn overview_keeps_its_height(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("rhythm-Paused");
    for cores in [8, 16, 32, 64] {
        for width in [720.0, 800.0, 900.0, 1000.0, 1400.0] {
            test.cx.simulate_resize(size(px(width), px(680.0)));
            let heights = [0, 20 << 10, 99 << 20, 5 << 30].map(|rate| {
                let snapshot = Snapshot {
                    system: SystemRow {
                        cpu_percent: Some(if rate == 0 { 0.0 } else { 100.0 }),
                        core_percent: vec![50.0; cores],
                        memory: Some(Memory {
                            total: 128 << 30,
                            available: if rate == 0 { 128 << 30 } else { 1 << 30 },
                            commit_used: 0,
                            commit_limit: 0,
                        }),
                        disks: Some(vec![DiskRate {
                            id: 0,
                            read_per_sec: rate,
                            write_per_sec: rate,
                            busy_percent: 0.0,
                        }]),
                        network: Some(NetworkRate {
                            received_per_sec: rate,
                            sent_per_sec: rate,
                        }),
                    },
                    ..Snapshot::default()
                };
                test.view.update(test.cx, |view, cx| {
                    view.table.show(Arc::new(snapshot));
                    cx.notify();
                });
                test.cx.run_until_parked();
                test.cx.debug_bounds("overview").unwrap().size.height
            });
            assert_eq!(heights, [heights[0]; 4], "{cores} processors, {width} px");
        }
    }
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
