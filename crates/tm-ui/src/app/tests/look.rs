//! The column at the left, the page about the machine, and what must not move.

use tm_core::Memory;

use super::*;

impl Test<'_> {
    /// Shows a machine with these disks. The collector must be paused.
    fn show_disks(&mut self, disks: &[u32]) {
        let disk = |&id| DiskRow {
            id,
            rate: Some(DiskRate {
                read_per_sec: 1 << 20,
                write_per_sec: 0,
                busy_percent: 40.0,
            }),
        };
        let snapshot = Snapshot {
            system: SystemRow {
                cpu_percent: Some(50.0),
                core_percent: vec![50.0; 16],
                memory: Some(Memory {
                    total: 4000,
                    available: 1000,
                    commit_used: 0,
                    commit_limit: 0,
                }),
                disks: Some(disks.iter().map(disk).collect()),
                ..SystemRow::default()
            },
            ..Snapshot::default()
        };
        self.view.update(self.cx, |view, cx| {
            view.taken += Duration::from_secs(1);
            view.history.push(view.taken, &snapshot.system);
            view.table.show(Arc::new(snapshot));
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    fn pause_on_the_machine(&mut self) {
        self.click("page-Performance");
        self.click("rhythm-Paused");
        // The sample in progress may still finish.
        thread::sleep(Duration::from_millis(100));
        while self.wakes.try_recv().is_ok() {}
        self.cx.run_until_parked();
    }

    fn chosen(&mut self) -> Series {
        self.view.read_with(self.cx, |view, _| {
            let cards = crate::machine::cards(view.table.system());
            cards[view.chosen_part(&cards)].series
        })
    }

    fn nav_width(&mut self) -> f32 {
        let bounds = self.cx.debug_bounds("pages").unwrap();
        bounds.size.width.into()
    }
}

#[gpui::test]
fn column_of_pages_opens_and_closes(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.cx.simulate_resize(size(px(1200.0), px(720.0)));
    let open = test.nav_width();
    test.click("nav");
    let closed = test.nav_width();
    assert!(open > 200.0 && closed < 60.0, "{open} {closed}");
    test.click("nav");
    assert!(test.nav_width() > 200.0);

    // A narrow window has no room for the names, and no button that would promise them.
    test.cx.simulate_resize(size(px(720.0), px(420.0)));
    assert!(test.nav_width() < 60.0);
    assert!(test.cx.debug_bounds("nav").is_none());
    test.click("page-Startup");
    let page = test.view.read_with(test.cx, |view, _| view.page);
    assert_eq!(page, Page::Startup);
}

#[gpui::test]
fn keys_still_work_when_the_window_gets_narrow(cx: &mut TestAppContext) {
    let test = Test::new(three(), cx);
    test.cx.simulate_resize(size(px(1200.0), px(720.0)));
    test.view.update_in(test.cx, |view, window, cx| {
        window.focus(&view.nav_focus, cx);
    });
    test.cx.simulate_resize(size(px(720.0), px(420.0)));
    test.cx.simulate_keystrokes("down");
    assert_eq!(test.selected(), Some(key(1)));
}

#[gpui::test]
fn keys_scroll_to_what_is_below(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.pause_on_the_machine();
    test.show_disks(&[0]);
    test.cx.simulate_resize(size(px(720.0), px(420.0)));
    let below = |test: &mut Test| test.cx.debug_bounds("cores").unwrap().bottom() > px(420.0);
    assert!(below(&mut test));
    test.click("card-Cpu");
    // From the cards to the numbers.
    test.cx.simulate_keystrokes("tab end");
    assert!(!below(&mut test));
    test.cx.simulate_keystrokes("home");
    assert!(below(&mut test));
    test.cx.simulate_keystrokes("pagedown pagedown pagedown");
    assert!(!below(&mut test));
    assert_eq!(test.chosen(), Series::Cpu, "the cards took the keys");
}

#[gpui::test]
fn machine_page_follows_the_snapshots(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("page-Performance");
    // At the first pace, the samples that this waits for would take longer than its patience.
    test.click("rhythm-Second");
    assert!(test.cx.debug_bounds("row-0").is_none(), "the other page");
    for chart in ["chart", "chart-Cpu", "chart-Memory", "chart-Network"] {
        let size = test.cx.debug_bounds(chart).unwrap().size;
        assert!(size.width > px(60.0) && size.height > px(40.0), "{chart}");
    }
    let count = |view: &TaskManager| view.history.points(Series::Memory, view.taken).count();
    let first = test.view.read_with(test.cx, |view, _| count(view));
    test.wait_until(|view| count(view) > first + 5);
}

#[gpui::test]
fn keys_and_mouse_choose_a_part(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.pause_on_the_machine();
    test.show_disks(&[0, 1]);
    test.click("card-Cpu");
    for (keys, series) in [
        ("up", Series::Cpu),
        ("down", Series::Memory),
        ("down", Series::Disk(0)),
        ("end", Series::Network),
        ("down", Series::Network),
        ("up", Series::Disk(1)),
        ("home", Series::Cpu),
    ] {
        test.cx.simulate_keystrokes(keys);
        assert_eq!(test.chosen(), series, "{keys}");
    }
    assert!(test.cx.debug_bounds("cores").is_some());
    test.click("card-Memory");
    assert_eq!(test.chosen(), Series::Memory);
    assert!(test.cx.debug_bounds("cores").is_none(), "not about memory");
}

#[gpui::test]
fn part_that_is_gone_makes_room_for_the_processors(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.pause_on_the_machine();
    test.show_disks(&[0, 1]);
    test.click("card-Disk(1)");
    test.show_disks(&[0]);
    assert_eq!(test.chosen(), Series::Cpu);
    assert!(test.cx.debug_bounds("cores").is_some());
    // The keys start from what is shown.
    test.cx.simulate_keystrokes("down");
    assert_eq!(test.chosen(), Series::Memory);
}

#[gpui::test]
fn pause_is_told_on_the_page_without_its_buttons(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("page-Performance");
    test.click("rhythm-Second");
    test.click("rhythm-Paused");
    test.click("rhythm-Paused");
    test.click("page-Processes");
    assert!(test.cx.debug_bounds("paused").is_some());
    test.click("go-on");
    assert!(test.cx.debug_bounds("paused").is_none());
    let rhythm = test.view.read_with(test.cx, |view, _| view.rhythm);
    assert_eq!(rhythm, Rhythm::Second, "as before the pause");
    test.cx.simulate_keystrokes("down");
    assert!(test.selected().is_some(), "the keys went elsewhere");
}

#[gpui::test]
fn table_stays_in_place(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.set_rhythm("rhythm-Paused");
    for width in [720.0, 900.0, 1200.0] {
        test.cx.simulate_resize(size(px(width), px(720.0)));
        test.view.update(test.cx, |view, cx| {
            view.table.select(None);
            cx.notify();
        });
        test.cx.run_until_parked();
        let before = test.cx.debug_bounds("row-0");
        assert!(before.is_some());
        test.click("row-1");
        assert_eq!(test.cx.debug_bounds("row-0"), before, "{width}");
    }
}

#[gpui::test]
fn buttons_act_on_the_selected_process(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("close");
    test.cx.run_until_parked();
    assert_eq!(test.control.calls(), [], "nothing is selected");
    test.click("row-1");
    test.click("close");
    pass_until(&mut test, |view| view.action.is_some());
    test.wait_until(|_| true);
    let deadline = Instant::now() + PATIENCE;
    while test.control.calls().is_empty() {
        assert!(Instant::now() < deadline, "nothing happened");
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(test.control.calls(), [("close", 2)]);
    // Nothing tells where the file is.
    test.click("locate");
    test.cx.run_until_parked();
    assert!(test.located.lock().unwrap().is_empty());
}

#[gpui::test]
fn colours_need_the_memory_of_the_machine(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let heat = |test: &Test| test.view.read_with(test.cx, |view, _| view.table.heat(0));
    assert_eq!(heat(&test), Some([0; 4]));
    test.pause_on_the_machine();
    test.view.update(test.cx, |view, _| {
        let mut snapshot = Snapshot {
            processes: view.table.rows().to_vec(),
            ..Snapshot::default()
        };
        snapshot.system.memory = Some(Memory {
            total: 100_000,
            available: 0,
            commit_used: 0,
            commit_limit: 0,
        });
        snapshot.processes[0].cpu_percent = Some(30.0);
        snapshot.processes[0].io_per_sec = Some(5 << 20);
        view.table.show(Arc::new(snapshot));
        assert_eq!(view.table.io_per_sec(), Some(5 << 20));
    });
    // 3,000 bytes are 3 percent.
    assert_eq!(heat(&test), Some([4, 3, 0, 3]));
}
