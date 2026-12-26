//! The page of the startup apps.

use tm_collector::{StartupEntry, StartupFile, StartupList, StartupStore};
use tm_core::StartupSource;

use super::*;

/// Keeps a list as Windows would, without touching Windows.
#[derive(Default)]
pub struct FakeStartup {
    /// While a test holds this lock, reading and switching hang.
    list: Mutex<StartupList>,
    /// While a test holds this lock, only reading hangs.
    slow_read: Mutex<()>,
    reads: AtomicU32,
    calls: Mutex<Vec<(StartupKey, Switch)>>,
    refusal: Mutex<Option<StartupError>>,
    settings_opened: AtomicU32,
}

impl FakeStartup {
    pub fn open_settings(self: &Arc<Self>) -> OpenSettings {
        let this = self.clone();
        Arc::new(move || {
            this.settings_opened.fetch_add(1, Ordering::Relaxed);
            Err(ControlError::Protected)
        })
    }

    fn switch(&self, key: &StartupKey, switch: Switch) -> Result<(), StartupError> {
        self.calls.lock().unwrap().push((key.clone(), switch));
        let mut list = self.list.lock().unwrap();
        if let Some(refusal) = self.refusal.lock().unwrap().clone() {
            return Err(refusal);
        }
        let mut entries = list.entries.iter_mut();
        entries.find(|entry| entry.key == *key).unwrap().switch = Some(switch);
        Ok(())
    }

    fn calls(&self) -> Vec<(String, Switch)> {
        let calls = self.calls.lock().unwrap();
        let name = |key: &StartupKey| key.name.to_string_lossy().into_owned();
        let calls = calls.iter().map(|(key, to)| (name(key), *to));
        calls.collect()
    }

    fn reads(&self) -> u32 {
        self.reads.load(Ordering::Relaxed)
    }
}

impl StartupStore for FakeStartup {
    fn read(&self) -> StartupList {
        drop(self.slow_read.lock().unwrap());
        let list = self.list.lock().unwrap().clone();
        self.reads.fetch_add(1, Ordering::Relaxed);
        list
    }

    fn set(&self, key: &StartupKey, switch: Switch) -> Result<(), StartupError> {
        self.switch(key, switch)
    }
}

fn entry(source: StartupSource, name: &str, switch: Option<Switch>) -> StartupEntry {
    StartupEntry {
        key: StartupKey {
            source,
            name: OsStr::new(name).into(),
        },
        switch,
        file: StartupFile::Found(OsStr::new(&format!(r"C:\{name}.exe")).into()),
    }
}

/// `beta` is of this user, `Alpha` of everyone, and nobody understands `gamma`.
fn entries() -> Vec<StartupEntry> {
    let mut gamma = entry(StartupSource::User, "gamma", None);
    gamma.file = StartupFile::Missing(OsStr::new(r"C:\gone.exe").into());
    vec![
        entry(StartupSource::User, "beta", Some(Switch::On)),
        gamma,
        entry(StartupSource::Machine, "Alpha", Some(Switch::Off)),
    ]
}

impl Test<'_> {
    /// Goes to the page, and waits for its list.
    fn open_startup(&mut self, entries: Vec<StartupEntry>) {
        self.startup.list.lock().unwrap().entries = entries;
        self.click("startup");
        self.wait_for_page(|page| page.is_read);
    }

    fn page<T>(&mut self, look: impl FnOnce(&StartupPage) -> T) -> T {
        let page = self.view.read_with(self.cx, |view, _| view.startup.clone());
        page.read_with(self.cx, |page, _| look(page))
    }

    fn wait_for_page(&mut self, done: impl Fn(&StartupPage) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.cx.run_until_parked();
            if self.page(&done) {
                return;
            }
            assert!(Instant::now() < deadline, "nothing happened");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits until the change is done and the list was read again after it.
    fn wait_for_change(&mut self, reads: u32) {
        self.wait_for_page(StartupPage::is_quiet);
        let deadline = Instant::now() + PATIENCE;
        while self.startup.reads() < reads {
            assert!(Instant::now() < deadline, "not read again");
            thread::sleep(Duration::from_millis(5));
        }
        self.wait_for_page(StartupPage::is_quiet);
    }

    fn message(&mut self) -> Option<(String, bool)> {
        self.page(StartupPage::shown_message)
    }
}

#[gpui::test]
fn page_is_read_when_it_is_opened(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    assert_eq!(test.startup.reads(), 0);
    test.open_startup(entries());
    assert_eq!(
        test.page(StartupPage::texts),
        [
            ["Alpha", "Tắt", "🛡 Mọi người dùng", r"C:\Alpha.exe"],
            ["beta", "Bật", "Của bạn", r"C:\beta.exe"],
            [
                "gamma",
                "Không rõ",
                "Của bạn",
                r"Không tìm thấy file: C:\gone.exe"
            ],
        ]
    );
    assert!(test.cx.debug_bounds("startup-row-2").is_some());
    assert!(test.cx.debug_bounds("row-0").is_some(), "the table stays");
    thread::sleep(QUIET);
    test.cx.run_until_parked();
    assert_eq!(test.startup.reads(), 1, "read without a reason");
}

#[gpui::test]
fn numbers_go_on_beside_the_list(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.click("rhythm-Second");
    test.open_startup(entries());
    let shown = test.view.read_with(test.cx, |view, _| view.shown);
    test.wait_until(|view| view.shown > shown);
    // The panel is about one thing at a time.
    test.click("row-1");
    assert!(test.cx.debug_bounds("startup-row-0").is_none());
    assert!(test.cx.debug_bounds("details").is_some());
    assert_eq!(test.selected(), Some(key(2)));
    test.click("startup");
    test.click("startup");
    assert!(test.cx.debug_bounds("panel").is_none());
    test.cx.simulate_keystrokes("down");
    assert!(test.selected().is_some(), "the keys went elsewhere");
}

#[gpui::test]
fn each_filter_belongs_to_its_list(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("alp");
    assert_eq!(test.page(|page| page.lines.len()), 1);
    assert_eq!(test.lines(), 3);
    test.click("search");
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("b.exe");
    assert_eq!(test.lines(), 1);
    assert_eq!(test.page(|page| page.lines.len()), 1);
    test.cx.simulate_keystrokes("escape");
    assert_eq!(test.lines(), 3);
    assert_eq!(test.page(|page| page.lines.len()), 1);
}

/// It covers the whole window, not only the panel.
#[gpui::test]
fn press_anywhere_closes_the_menu(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-1");
    test.cx.simulate_keystrokes("shift-f10");
    assert!(test.cx.debug_bounds("startup-menu").is_some());
    test.click("row-1");
    assert!(test.cx.debug_bounds("startup-menu").is_none());
    assert_eq!(test.selected(), None);
    assert!(test.cx.debug_bounds("startup-row-0").is_some());
}

#[gpui::test]
fn problem_with_the_numbers_does_not_hide_the_page(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.world.fail(SourceError::Unsupported {
        reason: "test".into(),
    });
    test.wait_until(|view| view.problem.is_some());
    test.open_startup(entries());
    assert!(test.cx.debug_bounds("startup-row-0").is_some());
}

#[gpui::test]
fn space_turns_off_and_on(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.cx.simulate_keystrokes("space");
    assert_eq!(test.startup.calls(), [], "nothing is selected");
    test.cx.simulate_keystrokes("down down space");
    test.wait_for_change(2);
    assert_eq!(test.page(StartupPage::texts)[1][1], "Tắt");
    let (message, is_problem) = test.message().unwrap();
    assert!(message.starts_with("Đã tắt mục beta,"), "{message}");
    assert!(!is_problem);
    test.cx.simulate_keystrokes("space");
    test.wait_for_change(3);
    assert_eq!(test.page(StartupPage::texts)[1][1], "Bật");
    let beta = |to| ("beta".into(), to);
    assert_eq!(test.startup.calls(), [beta(Switch::Off), beta(Switch::On)]);
}

#[gpui::test]
fn held_key_switches_once(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-1");
    for is_held in [false, true, true] {
        test.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("space").unwrap(),
            is_held,
            prefer_character_input: false,
        });
        test.wait_for_change(2);
    }
    assert_eq!(test.startup.calls().len(), 1);
}

#[gpui::test]
fn shared_entry_needs_the_app_with_rights(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    *test.startup.refusal.lock().unwrap() = Some(StartupError::NeedsAdministrator);
    test.click("startup-row-0");
    test.click("startup-toggle");
    test.wait_for_change(2);
    assert_eq!(test.page(StartupPage::texts)[0][1], "Tắt");
    let (message, is_problem) = test.message().unwrap();
    assert!(message.contains("quyền Administrator"), "{message}");
    assert!(is_problem);
    assert_eq!(test.windows.asked(), [], "only on request");
    test.click("startup-elevate");
    let windows = test.windows.clone();
    test.wait_until(|_| !windows.asked().is_empty());
    assert_eq!(windows.asked(), [Page::Startup]);
}

#[gpui::test]
fn other_refusals_offer_no_rights(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    *test.startup.refusal.lock().unwrap() = Some(StartupError::NotKept);
    test.click("startup-row-1");
    test.click("startup-toggle");
    test.wait_for_change(2);
    assert!(test.cx.debug_bounds("startup-message").is_some());
    assert!(test.cx.debug_bounds("startup-elevate").is_none());
}

#[gpui::test]
fn change_by_somebody_else_is_shown(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-1");
    test.startup.list.lock().unwrap().entries[0].switch = Some(Switch::Off);
    *test.startup.refusal.lock().unwrap() = Some(StartupError::Already);
    test.cx.simulate_keystrokes("space");
    test.wait_for_change(2);
    assert_eq!(test.page(StartupPage::texts)[1][1], "Tắt");
    let (message, is_problem) = test.message().unwrap();
    assert!(message.contains("nơi khác"), "{message}");
    assert!(is_problem);
    test.click("startup-dismiss");
    assert_eq!(test.message(), None);
}

#[gpui::test]
fn unknown_state_is_left_alone(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-2");
    assert!(test.cx.debug_bounds("startup-toggle").is_none());
    assert!(test.cx.debug_bounds("startup-locate").is_none(), "no file");
    test.cx.simulate_keystrokes("space");
    test.cx.run_until_parked();
    assert_eq!(test.startup.calls(), []);
    assert!(test.message().unwrap().0.contains("chưa hiểu"));
}

#[gpui::test]
fn hidden_entry_is_not_switched(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-1");
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("ALP");
    assert_eq!(test.page(|page| page.lines.len()), 1);
    test.cx.simulate_keystrokes("enter space");
    test.cx.run_until_parked();
    assert_eq!(test.startup.calls(), []);
    test.cx.simulate_keystrokes("ctrl-f");
    test.cx.simulate_input("zzz");
    assert!(test.cx.debug_bounds("startup-empty").is_some());
    test.cx.simulate_keystrokes("escape");
    assert_eq!(test.page(|page| page.lines.len()), 3);
}

#[gpui::test]
fn slow_windows_does_not_stop_the_window(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let startup = test.startup.clone();
    let hanging = startup.list.lock().unwrap();
    test.click("startup");
    assert!(test.cx.debug_bounds("startup-empty").is_some());
    test.click("panel-close");
    assert!(test.cx.debug_bounds("row-0").is_some());
    drop(hanging);
}

#[gpui::test]
fn one_change_at_a_time(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    let startup = test.startup.clone();
    let hanging = startup.list.lock().unwrap();
    test.click("startup-row-1");
    test.cx.simulate_keystrokes("space");
    assert!(test.message().unwrap().0.contains("đang làm"));
    test.click("startup-row-0");
    test.cx.simulate_keystrokes("space");
    drop(hanging);
    test.wait_for_change(2);
    assert_eq!(test.startup.calls().len(), 1);
}

#[gpui::test]
fn menu_acts_on_its_line(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    let position = test.center("startup-row-1");
    let press = |test: &mut Test| {
        let none = Modifiers::default();
        test.cx
            .simulate_mouse_down(position, MouseButton::Right, none);
        test.cx
            .simulate_mouse_up(position, MouseButton::Right, none);
    };
    press(&mut test);
    assert!(test.cx.debug_bounds("startup-menu").is_some());
    test.cx.simulate_keystrokes("escape");
    assert!(test.cx.debug_bounds("startup-menu").is_none());
    press(&mut test);
    test.cx.simulate_keystrokes("down down enter");
    test.wait_until(|_| true);
    let deadline = Instant::now() + PATIENCE;
    while test.located.lock().unwrap().is_empty() {
        assert!(Instant::now() < deadline, "not shown");
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*test.located.lock().unwrap(), [r"C:\beta.exe"]);
    test.cx.simulate_keystrokes("shift-f10 up up enter");
    test.wait_for_change(2);
    let expected = [("beta".into(), Switch::Off)];
    assert_eq!(test.startup.calls(), expected);
}

#[gpui::test]
fn refresh_key_reads_again(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-1");
    let mut list = entries();
    list.remove(0);
    test.startup.list.lock().unwrap().entries = list;
    test.cx.simulate_keystrokes("f5");
    test.wait_for_page(|page| page.lines.len() == 2);
    // What was selected is gone, so nothing is.
    test.cx.simulate_keystrokes("space");
    test.cx.run_until_parked();
    assert_eq!(test.startup.calls(), []);
}

#[gpui::test]
fn missing_source_is_told(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    assert!(test.cx.debug_bounds("startup-unread").is_none());
    let error = StartupError::NeedsAdministrator;
    test.startup.list.lock().unwrap().unread = vec![(StartupSource::Machine, error)];
    test.cx.simulate_keystrokes("f5");
    test.wait_for_page(|page| !page.unread.is_empty());
    assert!(test.cx.debug_bounds("startup-unread").is_some());
}

#[gpui::test]
fn settings_that_do_not_open_say_so(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-settings");
    test.wait_for_page(|page| page.message.is_some());
    assert_eq!(test.startup.settings_opened.load(Ordering::Relaxed), 1);
    assert!(test.message().unwrap().1);
}

/// The question belongs to the processes, and must not catch keys meant for this one.
#[gpui::test]
fn question_does_not_come_up_beside_the_startup_apps(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.control.without_window.lock().unwrap().insert(1);
    let control = test.control.clone();
    let hanging = control.hang.lock().unwrap();
    test.click("row-0");
    test.cx.simulate_keystrokes("delete");
    test.open_startup(entries());
    drop(hanging);
    test.wait_until(|view| {
        let action = view.action.as_ref();
        action.is_some_and(|action| action.state == State::StillOpen)
    });
}

#[gpui::test]
fn message_that_goes_leaves_the_keys_here(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    *test.windows.answer.lock().unwrap() = Err(ElevateError::Windows {
        call: "ShellExecuteExW",
        code: 5,
    });
    test.open_startup(entries());
    test.click("restart-elevated");
    test.wait_until(|view| matches!(view.restart, Some(Restart::Failed(_))));
    test.click("restart-dismiss");
    test.cx.simulate_keystrokes("down");
    assert_eq!(test.page(StartupPage::selected_line), Some(0));
}

/// Until the list is there again, the row still shows the old state.
#[gpui::test]
fn second_press_waits_for_the_new_list(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-1");
    let startup = test.startup.clone();
    let slow = startup.slow_read.lock().unwrap();
    test.cx.simulate_keystrokes("space");
    let deadline = Instant::now() + PATIENCE;
    while startup.calls().is_empty() {
        assert!(Instant::now() < deadline, "not switched");
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(QUIET);
    test.cx.run_until_parked();
    test.cx.simulate_keystrokes("space f5");
    test.cx.run_until_parked();
    assert_eq!(startup.calls().len(), 1);
    drop(slow);
    test.wait_for_change(2);
    assert_eq!(test.page(StartupPage::texts)[1][1], "Tắt");
}

#[gpui::test]
fn open_menu_does_what_it_says(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-1");
    test.cx.simulate_keystrokes("f5 shift-f10");
    test.startup.list.lock().unwrap().entries[0].switch = Some(Switch::Off);
    let page = test.view.read_with(test.cx, |view, _| view.startup.clone());
    page.update(test.cx, |page, cx| page.read(cx));
    test.wait_for_page(|page| page.texts()[1][1] == "Tắt");
    test.cx.simulate_keystrokes("down enter");
    test.wait_for_page(StartupPage::is_quiet);
    let expected = [("beta".into(), Switch::Off)];
    assert_eq!(test.startup.calls(), expected);
}

#[gpui::test]
fn keys_work_wherever_the_focus_is(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.cx.simulate_keystrokes("ctrl-f shift-tab ctrl-f");
    test.cx.simulate_input("alp");
    assert_eq!(test.page(|page| page.lines.len()), 1);
    test.cx.simulate_keystrokes("escape shift-tab f5");
    test.wait_for_change(2);
}

#[gpui::test]
fn button_that_goes_away_gives_the_focus_back(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-1");
    test.startup.list.lock().unwrap().entries.remove(0);
    *test.startup.refusal.lock().unwrap() = Some(StartupError::Gone);
    test.click("startup-toggle");
    test.wait_for_page(|page| page.is_quiet() && page.lines.len() == 2);
    test.cx.simulate_keystrokes("down");
    test.wait_for_page(|page| page.commands().len() == 2);
}

#[gpui::test]
fn result_waits_for_the_user_to_come_back(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    test.click("startup-row-1");
    *test.startup.refusal.lock().unwrap() = Some(StartupError::NotKept);
    let startup = test.startup.clone();
    let hanging = startup.list.lock().unwrap();
    test.cx.simulate_keystrokes("space");
    test.click("panel-close");
    drop(hanging);
    test.wait_for_change(2);
    test.click("startup");
    assert!(test.message().unwrap().0.contains("không giữ"));
    test.click("panel-close");
    test.click("startup");
    assert_eq!(test.message(), None, "seen already");
}

/// Windows may ask another computer for the icon of a link.
#[gpui::test]
fn link_gets_no_icon(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    let link = |name: &str| {
        let mut link = entry(StartupSource::UserFolder, name, Some(Switch::On));
        link.file = StartupFile::Found(OsStr::new(&format!(r"C:\{name}")).into());
        link
    };
    test.open_startup(vec![
        link("a.URL"),
        link("b.lnk"),
        entry(StartupSource::User, "z", None),
    ]);
    let deadline = Instant::now() + PATIENCE;
    while test.icons_asked.lock().unwrap().is_empty() {
        assert!(Instant::now() < deadline, "no icon at all");
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*test.icons_asked.lock().unwrap(), [r"C:\z.exe"]);
}

#[gpui::test]
fn switch_in_the_line_changes_its_entry(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    assert!(test.cx.debug_bounds("startup-switch-2").is_none());
    test.click("startup-switch-1");
    test.wait_for_change(2);
    let expected = [("beta".into(), Switch::Off)];
    assert_eq!(test.startup.calls(), expected);
    assert_eq!(test.page(StartupPage::texts)[1][1], "Tắt");
    assert_eq!(test.page(StartupPage::selected_line), Some(1));
}

#[gpui::test]
fn double_click_on_a_switch_changes_it_once(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    let position = test.center("startup-switch-1");
    for (click_count, reads) in [(1, 2), (2, 2)] {
        let (button, modifiers) = (gpui::MouseButton::Left, gpui::Modifiers::default());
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
        test.wait_for_change(reads);
    }
    assert_eq!(test.startup.calls().len(), 1);
}

#[gpui::test]
fn list_that_moves_under_a_press_is_not_switched(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    let position = test.center("startup-switch-1");
    let (button, modifiers) = (gpui::MouseButton::Left, gpui::Modifiers::default());
    test.cx.simulate_mouse_down(position, button, modifiers);
    let page = test.view.read_with(test.cx, |view, _| view.startup.clone());
    page.update(test.cx, |page, cx| {
        // Now the line of `Alpha`, which has a switch too.
        page.rows.swap(0, 1);
        cx.notify();
    });
    test.cx.simulate_mouse_up(position, button, modifiers);
    test.cx.run_until_parked();
    assert_eq!(test.startup.calls(), []);
}

#[gpui::test]
fn selecting_an_entry_does_not_move_the_list(cx: &mut TestAppContext) {
    let mut test = Test::new(three(), cx);
    test.open_startup(entries());
    for width in [720.0, 900.0, 1200.0] {
        test.cx.simulate_resize(size(px(width), px(720.0)));
        let before = test.cx.debug_bounds("startup-row-0");
        for row in ["startup-row-2", "startup-row-1", "startup-row-0"] {
            test.click(row);
            assert_eq!(test.cx.debug_bounds("startup-row-0"), before, "{width}");
        }
    }
}
