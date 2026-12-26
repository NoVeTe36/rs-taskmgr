//! The tiles, the panel at the right, and what must not move.

use tm_core::Memory;

use super::*;
use crate::actions::Verb;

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
        let mut snapshot = Snapshot {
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
            snapshot.processes = view.table.rows().to_vec();
            view.table.show(Arc::new(snapshot));
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    fn pause(&mut self) {
        self.click("rhythm-Paused");
        // The sample in progress may still finish.
        thread::sleep(Duration::from_millis(100));
        while self.wakes.try_recv().is_ok() {}
        self.cx.run_until_parked();
    }

    fn has(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn page_shown(&self) -> Page {
        self.view.read_with(self.cx, |view, _| view.page)
    }
}

#[gpui::test]
fn everything_fits_the_smallest_window(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.pause();
    test.show_disks(&[0, 1]);
    for (width, height) in [(720.0, 420.0), (720.0, 540.0), (1200.0, 720.0)] {
        test.cx.simulate_resize(size(px(width), px(height)));
        for opener in ["row-0", "tile-Cpu", "tile-Disks", "startup"] {
            test.click(opener);
            let places = [
                "search",
                "startup",
                "tile-Network",
                "bottom",
                "restart-elevated",
                "panel",
            ];
            for place in places {
                let bounds = test.cx.debug_bounds(place);
                let bounds = bounds.unwrap_or_else(|| panic!("{place} after {opener}"));
                let is_inside = bounds.right() <= px(width) && bounds.bottom() <= px(height);
                assert!(is_inside, "{place} after {opener}: {bounds:?}");
                assert!(bounds.size.width > px(80.0), "{place}: {bounds:?}");
            }
        }
        test.click("panel-close");
    }
}

#[gpui::test]
fn keys_scroll_to_what_is_below(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.pause();
    test.show_disks(&[0]);
    test.cx.simulate_resize(size(px(720.0), px(520.0)));
    test.click("tile-Cpu");
    let below = |test: &mut Test| {
        let end = test.cx.debug_bounds("bottom").unwrap().top();
        test.cx.debug_bounds("cores").unwrap().bottom() > end
    };
    assert!(below(&mut test));
    test.cx.simulate_keystrokes("end");
    assert!(!below(&mut test));
    test.cx.simulate_keystrokes("home");
    assert!(below(&mut test));
    test.cx.simulate_keystrokes("pagedown pagedown pagedown");
    assert!(!below(&mut test));
    // Another part starts at its top.
    test.click("tile-Memory");
    test.click("tile-Cpu");
    assert!(below(&mut test));
}

#[gpui::test]
fn tiles_follow_the_snapshots(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    // At the first pace, the samples that this waits for would take longer than its patience.
    test.click("rhythm-Second");
    for chart in ["chart-Cpu", "chart-Memory", "chart-Disks", "chart-Network"] {
        let size = test.cx.debug_bounds(chart).unwrap().size;
        assert!(
            size.width > px(60.0) && size.height > px(35.0),
            "{chart}: {size:?}"
        );
    }
    assert!(!test.has("tile-Gpus"), "there is no adapter");
    let count = |view: &TaskManager| view.history.points(Series::Memory, view.taken).count();
    let first = test.view.read_with(test.cx, |view, _| count(view));
    test.wait_until(|view| count(view) > first + 5);
}

#[gpui::test]
fn tile_opens_its_part_and_closes_it(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.pause();
    test.show_disks(&[0, 1]);
    assert!(!test.has("panel"));
    test.click("tile-Cpu");
    assert!(test.has("cores") && test.has("part-Cpu"));
    test.click("tile-Disks");
    assert!(!test.has("cores"), "not about the disks");
    assert!(test.has("part-Disk(0)") && test.has("part-Disk(1)"));
    test.click("tile-Disks");
    assert!(!test.has("panel"));
    test.click("tile-Memory");
    test.click("panel-close");
    assert!(!test.has("panel"));
    assert!(is_focused(&mut test, |view, _| view.list_focus.clone()));
}

#[gpui::test]
fn tile_works_with_the_keyboard(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    // Past the titles of the columns.
    for _ in 0..10 {
        test.cx.simulate_keystrokes("shift-tab");
        answer(&mut test, "enter");
        if test.page_shown() == Page::Performance {
            break;
        }
    }
    assert!(test.has("part"));
    answer(&mut test, "enter");
    assert!(!test.has("part"), "the same key closes it");
}

/// Both halves of a double click on what asks, where the answer comes up below the mouse.
#[gpui::test]
fn double_click_does_not_answer_its_own_question(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-1");
    test.click("end-tree");
    let position = test.center("yes");
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    let mut press = |click_count| {
        test.cx.simulate_event(gpui::MouseDownEvent {
            position,
            modifiers,
            button,
            click_count,
            first_mouse: false,
        });
        test.cx.simulate_event(gpui::MouseUpEvent {
            position,
            modifiers,
            button,
            click_count,
        });
        test.view.read_with(test.cx, |view, _| {
            view.action.as_ref().unwrap().state.clone()
        })
    };
    assert_eq!(press(2), State::Asking);
    assert_ne!(press(1), State::Asking);
}

#[gpui::test]
fn title_bar_does_not_answer_the_question(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-1");
    test.click("end");
    for place in ["cover-grip", "Thu nhỏ"] {
        test.click(place);
        assert!(test.has("question"), "{place}");
    }
}

#[gpui::test]
fn press_in_the_panel_leaves_the_keys_to_the_list(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-0");
    for place in ["panel", "details", "resume"] {
        test.click(place);
        assert!(
            is_focused(&mut test, |view, _| view.list_focus.clone()),
            "{place}"
        );
    }
    test.cx.simulate_keystrokes("down");
    assert_eq!(test.selected(), Some(key(2)));
}

#[gpui::test]
fn part_that_is_gone_closes_the_panel(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.pause();
    test.show_disks(&[0, 1]);
    test.view.update(test.cx, |view, cx| {
        view.page = Page::Performance;
        view.chosen = Tile::Gpus;
        cx.notify();
    });
    test.view.update_in(test.cx, |view, window, cx| {
        window.focus(&view.body_focus, cx);
    });
    test.cx.run_until_parked();
    assert!(!test.has("panel"));
    // One disk less is not the end of the disks.
    test.click("tile-Disks");
    test.show_disks(&[0]);
    assert!(test.has("part-Disk(0)") && !test.has("part-Disk(1)"));
}

#[gpui::test]
fn focus_does_not_go_with_the_process(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-2");
    test.view.update_in(test.cx, |view, window, cx| {
        window.focus(&view.body_focus, cx);
    });
    test.cx.run_until_parked();
    assert!(!is_focused(&mut test, |view, _| view.list_focus.clone()));
    test.change(three()[..2].to_vec());
    assert!(!test.has("panel"));
    test.cx.simulate_keystrokes("down");
    assert_eq!(test.selected(), Some(key(1)));
}

#[gpui::test]
fn selected_line_takes_the_panel(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("tile-Memory");
    test.click("row-1");
    assert!(test.has("details") && !test.has("part"));
    test.click("tile-Memory");
    assert!(test.has("part") && !test.has("details"));
    // The keys of the list lead back to it.
    test.view.update_in(test.cx, |view, window, cx| {
        window.focus(&view.list_focus, cx);
    });
    test.cx.simulate_keystrokes("down");
    assert!(test.has("details"));
    test.click("panel-close");
    assert_eq!(test.selected(), None);
}

#[gpui::test]
fn narrow_window_leaves_columns_out(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.cx.simulate_resize(size(px(1200.0), px(720.0)));
    test.click("row-0");
    assert!(test.has("header-PrivateBytes") && test.has("header-Pid"));
    test.cx.simulate_resize(size(px(720.0), px(520.0)));
    assert!(!test.has("header-PrivateBytes") && !test.has("header-Pid"));
    assert!(test.has("header-Cpu") && test.has("header-WorkingSet"));
    assert!(test.cx.debug_bounds("header-Name").unwrap().size.width > px(140.0));
}

#[gpui::test]
fn table_stays_in_place(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("rhythm-Paused");
    for width in [720.0, 900.0, 1200.0] {
        test.cx.simulate_resize(size(px(width), px(720.0)));
        test.view.update(test.cx, |view, cx| {
            view.table.select(None);
            cx.notify();
        });
        test.cx.run_until_parked();
        let place = |test: &mut Test| test.cx.debug_bounds("row-0").unwrap().origin;
        let before = place(&mut test);
        test.click("row-1");
        assert_eq!(place(&mut test), before, "{width}");
    }
}

#[gpui::test]
fn buttons_act_on_the_selected_process(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    assert!(!test.has("close"), "nothing is selected");
    let after = |test: &mut Test, count| {
        let deadline = Instant::now() + PATIENCE;
        while test.control.calls().len() < count {
            assert!(Instant::now() < deadline, "nothing happened");
            test.cx.run_until_parked();
            thread::sleep(Duration::from_millis(5));
        }
        *test.control.calls().last().unwrap()
    };
    test.click("row-1");
    test.click("close");
    assert_eq!(after(&mut test, 1), ("close", 2));
    test.click("resume");
    assert_eq!(after(&mut test, 2), ("resume", 2));
    for (button, verb) in [
        ("end", Verb::End),
        ("suspend", Verb::Suspend),
        ("end-tree", Verb::EndTree),
    ] {
        test.click(button);
        let asked = test.view.read_with(test.cx, |view, _| {
            let action = view.action.as_ref().unwrap();
            (action.verb, action.state.clone())
        });
        assert_eq!(asked, (verb, State::Asking));
        test.cx.simulate_keystrokes("escape");
    }
    // Nothing tells where the file is.
    test.click("locate");
    test.cx.run_until_parked();
    assert!(test.located.lock().unwrap().is_empty());
}

#[gpui::test]
fn priority_button_opens_the_priorities(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("row-0");
    test.click("priority");
    let names = test
        .view
        .read_with(test.cx, |view, _| view.menu.as_ref().unwrap().names());
    assert_eq!(names.first(), Some(&"Cao"));
    assert_eq!(names.len(), 5);
    test.cx.simulate_keystrokes("escape");
    assert!(!test.has("menu"));
}

#[gpui::test]
fn colours_need_the_memory_of_the_machine(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let heat = |test: &Test| test.view.read_with(test.cx, |view, _| view.table.heat(0));
    assert_eq!(heat(&test), Some([0; 4]));
    test.pause();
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
