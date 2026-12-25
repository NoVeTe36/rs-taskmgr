//! The page of the apps that start with Windows.
//!
//! It reads the list when it is opened, after each change and when the user asks, and does
//! nothing in between.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AccessibleAction, AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable,
    KeyBinding, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, Role, ScrollStrategy,
    Subscription, Task, UniformListScrollHandle, Window, actions, anchored, deferred, div, img,
    point, prelude::*, px, uniform_list,
};
use tm_collector::{
    ControlError, ElevateError, StartupEntry, StartupError, StartupFile, StartupKey, StartupList,
    StartupStore,
};
use tm_core::{Folded, StartupSource, Switch};

use crate::actions::{Elevation, Locate, away};
use crate::app::{Escape, GoToFilter, NextControl, PreviousControl};
use crate::control::{Glyph, button, command, mark, title_row};
use crate::format::shown_text;
use crate::icons::Icons;
use crate::input::{Changed, TextInput};
use crate::list::{Down, First, ICON_SIZE, Last, OpenMenu, PageDown, PageUp, Up};
use crate::menu::Choose;
use crate::scrollbar::thumb;
use crate::text;
use crate::theme::Theme;

actions!(startup, [Refresh]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("f5", Refresh, None)]);
}

/// Opens the page of Windows' settings about startup apps. Runs on a thread of its own.
pub type OpenSettings = Arc<dyn Fn() -> Result<(), ControlError> + Send + Sync>;

const NAME_LIMIT: usize = 200;
const PATH_LIMIT: usize = 1024;
const SCROLLBAR_WIDTH: Pixels = px(12.0);
const ROW_HEIGHT: Pixels = px(40.0);
const HEADER_HEIGHT: Pixels = px(34.0);

/// What the page needs from the platform.
pub struct StartupServices {
    pub store: Arc<dyn StartupStore>,
    pub locate: Locate,
    pub elevation: Option<Arc<dyn Elevation>>,
    pub open_settings: OpenSettings,
}

/// One entry, ready to be shown.
pub(crate) struct Row {
    entry: StartupEntry,
    name: String,
    folded: Folded,
}

impl Row {
    fn new(entry: StartupEntry) -> Self {
        let name = shown_name(&entry.key);
        let path = match &entry.file {
            StartupFile::Found(path) | StartupFile::Missing(path) | StartupFile::Remote(path) => {
                path
            }
        };
        Self {
            folded: Folded::new(OsStr::new(&name), Some(path)),
            name,
            entry,
        }
    }

    /// The file to show in Explorer.
    fn file(&self) -> Option<&Arc<OsStr>> {
        match &self.entry.file {
            StartupFile::Found(path) | StartupFile::Remote(path) => Some(path),
            StartupFile::Missing(_) => None,
        }
    }

    /// Its source, its file and its state.
    fn cells(&self) -> [String; 3] {
        let StartupEntry { key, switch, file } = &self.entry;
        let file = match file {
            StartupFile::Found(path) => shown_text(path, PATH_LIMIT),
            StartupFile::Missing(path) => text::missing(&shown_text(path, PATH_LIMIT)),
            StartupFile::Remote(path) => text::remote(&shown_text(path, PATH_LIMIT)),
        };
        [
            text::startup_source(key.source).into(),
            file,
            text::switch(*switch).into(),
        ]
    }
}

/// Whether it is a shortcut to a file or to a web page.
fn is_link(path: &OsStr) -> bool {
    let end = Path::new(path).extension();
    end.is_some_and(|end| end.eq_ignore_ascii_case("lnk") || end.eq_ignore_ascii_case("url"))
}

/// Without the extension of a shortcut, as Explorer shows it.
fn shown_name(key: &StartupKey) -> String {
    let path = Path::new(&*key.name);
    let is_file = matches!(
        key.source,
        StartupSource::UserFolder | StartupSource::MachineFolder
    );
    let name = match path.file_stem() {
        Some(stem) if is_file && is_link(&key.name) => stem,
        _ => &key.name,
    };
    if name.is_empty() {
        return text::UNNAMED.into();
    }
    shown_text(name, NAME_LIMIT)
}

/// What became of the last thing that the user did here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    text: String,
    is_problem: bool,
}

/// Why nothing was switched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Startup(StartupError),
    Elevate(ElevateError),
    /// The thread for it did not start, or stopped halfway.
    Broken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// Makes it so, whatever it is by then.
    Switch(Switch),
    Locate,
}

struct Menu {
    position: Point<Pixels>,
    commands: Vec<Command>,
    /// The one that Enter chooses.
    current: Option<usize>,
}

pub(crate) struct StartupPage {
    services: StartupServices,
    icons: Rc<RefCell<Icons>>,
    /// In the order of their names.
    pub(crate) rows: Vec<Row>,
    /// The rows that fit the filter.
    pub(crate) lines: Vec<usize>,
    pub(crate) unread: Vec<(StartupSource, StartupError)>,
    /// Whether a list was ever here.
    pub(crate) is_read: bool,
    /// Whether the last list did not come.
    is_broken: bool,
    selected: Option<StartupKey>,
    /// Waits for a list. A newer one takes its place.
    reading: Task<()>,
    /// Waits for the change that is under way. There is only one at a time.
    /// It ends with the list that is read after it.
    changing: Option<Task<()>>,
    opening: Task<()>,
    pub(crate) message: Option<Message>,
    menu: Option<Menu>,
    menu_focus: FocusHandle,
    toggle_focus: FocusHandle,
    locate_focus: FocusHandle,
    filter: Entity<TextInput>,
    list_focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _filtering: Subscription,
}

impl StartupPage {
    pub fn new(
        services: StartupServices,
        icons: Rc<RefCell<Icons>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| TextInput::new(text::STARTUP_FILTER, cx));
        Self {
            services,
            icons,
            rows: Vec::new(),
            lines: Vec::new(),
            unread: Vec::new(),
            is_read: false,
            is_broken: false,
            selected: None,
            reading: Task::ready(()),
            changing: None,
            opening: Task::ready(()),
            message: None,
            menu: None,
            menu_focus: cx.focus_handle(),
            toggle_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            locate_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            _filtering: cx.subscribe(&filter, |this, _, _: &Changed, cx| {
                this.arrange(cx);
                cx.notify();
            }),
            filter,
            list_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// The user has come to the page.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.list_focus, cx);
        self.menu = None;
        self.read(cx);
    }

    /// The user has gone to another page.
    pub fn close(&mut self) {
        self.menu = None;
        // Was on the screen. What comes after this is still there when the user is back.
        if self.changing.is_none() {
            self.message = None;
        }
    }

    pub fn go_to_filter(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.filter.focus_handle(cx), cx);
    }

    pub fn go_to_list(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.list_focus, cx);
    }

    /// Empties the filter, or leaves it if it is empty.
    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cleared = self
            .filter
            .update(cx, |filter, cx| filter.clear(window, cx));
        if !cleared {
            self.go_to_list(window, cx);
        }
    }

    /// Reads the list anew. What is there stays until then.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        // A change reads the list itself, and an earlier one would be out of date.
        if self.changing.is_some() {
            return;
        }
        let store = self.services.store.clone();
        let read = away(move || store.read());
        self.reading = cx.spawn(async move |this, cx| {
            let list = read.recv().await;
            // Fails only when the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.show(list.ok(), cx);
            });
        });
    }

    /// `None` if the thread that reads did not start, or stopped halfway.
    fn show(&mut self, list: Option<StartupList>, cx: &mut Context<Self>) {
        cx.notify();
        self.is_broken = list.is_none();
        let Some(list) = list else {
            self.say(text::STARTUP_NOT_READ.into(), true);
            return;
        };
        self.rows = list.entries.into_iter().map(Row::new).collect();
        // Those of the same name stay in the order of their sources.
        self.rows.sort_by(|a, b| a.folded.name.cmp(&b.folded.name));
        self.unread = list.unread;
        self.is_read = true;
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let wanted = Folded::new(OsStr::new(self.filter.read(cx).text().trim()), None).name;
        let rows = self.rows.iter().enumerate();
        let fitting = rows.filter(|(_, row)| row.folded.name.contains(&*wanted));
        self.lines = fitting.map(|(position, _)| position).collect();
    }

    fn say(&mut self, text: String, is_problem: bool) {
        self.message = Some(Message { text, is_problem });
    }

    fn row(&self, line: usize) -> Option<&Row> {
        self.rows.get(*self.lines.get(line)?)
    }

    pub(crate) fn selected_line(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        (0..self.lines.len())
            .find(|&line| self.row(line).is_some_and(|row| row.entry.key == *selected))
    }

    /// The selected row. Nothing happens to one that the filter hides.
    fn selected_row(&self) -> Option<&Row> {
        self.row(self.selected_line()?)
    }

    /// Turns the selected entry on if it is off, and off if it is on.
    fn toggle(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        match row.entry.switch {
            Some(switch) => self.switch(switch.other(), cx),
            None if self.changing.is_none() => {
                let refusal = Refusal::Startup(StartupError::Unknown);
                self.say(text::not_switched(&row.name, &refusal), true);
                cx.notify();
            }
            None => {}
        }
    }

    fn switch(&mut self, switch: Switch, cx: &mut Context<Self>) {
        if self.changing.is_some() {
            return;
        }
        let Some(row) = self.selected_row() else {
            return;
        };
        let (key, name) = (row.entry.key.clone(), row.name.clone());
        cx.notify();
        self.reading = Task::ready(());
        let elevation = self.services.elevation.clone();
        let elevation = elevation.filter(|_| key.source.is_for_everyone());
        self.say(text::switching(&name, switch, elevation.is_some()), false);
        let store = self.services.store.clone();
        let switching = store.clone();
        let work = away(move || match elevation {
            Some(elevation) => match elevation.switch_startup(&key, switch) {
                Ok(result) => result.map_err(Refusal::Startup),
                Err(error) => Err(Refusal::Elevate(error)),
            },
            None => switching.set(&key, switch).map_err(Refusal::Startup),
        });
        self.changing = Some(cx.spawn(async move |this, cx| {
            let result = work.recv().await.unwrap_or(Err(Refusal::Broken));
            // Also after a failure: the list may be out of date.
            let list = away(move || store.read()).recv().await.ok();
            // Fails only when the window is gone.
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.say(text::switched(&name, switch), false),
                    Err(refusal) => {
                        let is_problem = refusal != Refusal::Elevate(ElevateError::Cancelled);
                        this.say(text::not_switched(&name, &refusal), is_problem);
                    }
                }
                this.show(list, cx);
                // This task is what `changing` holds, and it is done after this.
                this.changing = None;
            });
        }));
    }

    fn locate(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let Some(path) = row.file().cloned() else {
            return;
        };
        let locate = self.services.locate.clone();
        let failed = text::not_located(&row.name);
        self.start(move || locate(&path), failed, cx);
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        let open = self.services.open_settings.clone();
        self.start(move || open(), text::SETTINGS_NOT_OPENED.into(), cx);
    }

    /// Opens something outside of this window. Says so only if it fails.
    fn start(
        &mut self,
        work: impl FnOnce() -> Result<(), ControlError> + Send + 'static,
        failed: String,
        cx: &mut Context<Self>,
    ) {
        let work = away(work);
        self.opening = cx.spawn(async move |this, cx| {
            let reason = match work.recv().await {
                Ok(Ok(())) => return,
                Ok(Err(error)) => format!(" ({})", text::refusal(&error)),
                Err(_) => String::new(),
            };
            // Fails only when the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.say(format!("{failed}{reason}."), true);
                cx.notify();
            });
        });
    }

    fn select(&mut self, key: &StartupKey, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.list_focus, cx);
        self.selected = Some(key.clone());
        cx.notify();
    }

    fn go_to(&mut self, line: usize, cx: &mut Context<Self>) {
        let line = line.min(self.lines.len().saturating_sub(1));
        if let Some(row) = self.row(line) {
            self.selected = Some(row.entry.key.clone());
            self.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// Moves the selection by so many lines. Without one, it starts at the top.
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let line = match self.selected_line() {
            Some(line) => line.saturating_add_signed(by),
            None => 0,
        };
        self.go_to(line, cx);
    }

    /// How many lines a page key moves.
    fn page(&self) -> isize {
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        ((height / ROW_HEIGHT) as isize - 1).max(1)
    }

    pub(crate) fn commands(&self) -> Vec<Command> {
        let row = self.selected_row();
        let switch = row.and_then(|row| row.entry.switch).map(Switch::other);
        let file = row.and_then(Row::file);
        let commands = [switch.map(Command::Switch), file.map(|_| Command::Locate)];
        commands.into_iter().flatten().collect()
    }

    pub(crate) fn name_of(&self, command: Command) -> String {
        match command {
            Command::Locate => text::LOCATE.into(),
            Command::Switch(switch) => {
                let row = self.selected_row();
                let is_shared = row.is_some_and(|row| row.entry.key.source.is_for_everyone());
                let shield = if is_shared && self.services.elevation.is_some() {
                    "🛡 "
                } else {
                    ""
                };
                format!("{shield}{}", text::switch(Some(switch)))
            }
        }
    }

    fn perform(&mut self, command: Command, cx: &mut Context<Self>) {
        match command {
            Command::Switch(switch) => self.switch(switch, cx),
            Command::Locate => self.locate(cx),
        }
    }

    fn open_menu(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.commands();
        if !commands.is_empty() {
            self.menu = Some(Menu {
                position,
                commands,
                current: None,
            });
            window.focus(&self.menu_focus, cx);
            cx.notify();
        }
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    fn choose(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(window, cx);
        self.perform(command, cx);
    }

    /// Goes to the next entry of the menu, or to the previous one, and around the ends.
    fn move_in_menu(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.menu {
            let count = menu.commands.len();
            menu.current = Some(match (menu.current, forward) {
                (None, true) => 0,
                (None, false) => count - 1,
                (Some(current), true) => (current + 1) % count,
                (Some(current), false) => (current + count - 1) % count,
            });
            cx.notify();
        }
    }

    /// Below the start of the selected line, or as near as the list goes.
    fn selected_position(&self) -> Option<Point<Pixels>> {
        let line = self.selected_line()?;
        let handle = self.scroll.0.borrow().base_handle.clone();
        let (list, offset) = (handle.bounds(), handle.offset().y);
        let below = ROW_HEIGHT * (line + 1) as f32 + offset;
        let down = below.clamp(px(0.0), list.size.height);
        Some(list.origin + point(px(24.0), down))
    }

    /// What can be done with the selected entry. Always as high, so that the list does not move.
    fn render_selection(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let buttons = self.commands().into_iter().map(|command| {
            let name = self.name_of(command);
            let (id, focus) = match command {
                Command::Switch(_) => ("startup-toggle", &self.toggle_focus),
                Command::Locate => ("startup-locate", &self.locate_focus),
            };
            button(id, name.clone(), theme)
                .debug_selector(|| id.into())
                .track_focus(focus)
                .px_3()
                .py_1()
                .border_color(theme.border)
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    // The second half of a double click would undo the first.
                    if event.click_count() < 2 {
                        this.perform(command, cx);
                    }
                }))
                .child(name)
        });
        let name = match self.selected_row() {
            Some(row) => row.name.clone(),
            None => text::NO_ENTRY_SELECTED.into(),
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .h(px(44.0))
            .pl_5()
            .pr_3()
            .border_t_1()
            .border_color(theme.border)
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(buttons)
    }

    fn render_title(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        title_row(text::STARTUP, theme)
            .child(div().w(px(250.0)).child(self.filter.clone()))
            .child(
                command(
                    "startup-settings",
                    Glyph::Settings,
                    text::STARTUP_SETTINGS,
                    theme,
                )
                .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
            )
    }

    fn render_list(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = uniform_list(
            "startup-rows",
            self.lines.len(),
            cx.processor(move |this, lines: std::ops::Range<usize>, _, cx| {
                lines
                    .filter_map(|line| this.render_line(line, theme, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let nothing = match (self.is_read, self.rows.is_empty()) {
            _ if !self.lines.is_empty() || self.is_broken => None,
            (false, _) => Some(text::STARTUP_READING),
            (true, true) => Some(text::NO_STARTUP),
            (true, false) => Some(text::NO_STARTUP_MATCH),
        };
        let handle = self.scroll.0.borrow().base_handle.clone();
        let content = ROW_HEIGHT * self.lines.len() as f32;
        let thumb = thumb(
            handle.bounds().size.height.into(),
            content.into(),
            (-handle.offset().y).into(),
        );
        div()
            .id("startup-list")
            .role(Role::List)
            .aria_label(text::STARTUP)
            .key_context("List")
            .track_focus(&self.list_focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| this.step(-this.page(), cx)))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| this.step(this.page(), cx)))
            .on_action(cx.listener(|this, _: &First, _, cx| this.go_to(0, cx)))
            .on_action(cx.listener(|this, _: &Last, _, cx| this.go_to(usize::MAX, cx)))
            .on_action(cx.listener(|this, _: &OpenMenu, window, cx| {
                if let Some(position) = this.selected_position() {
                    this.open_menu(position, window, cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let stroke = &event.keystroke;
                // A held key would turn the entry on and off again and again.
                if stroke.key == "space" && !stroke.modifiers.modified() && !event.is_held {
                    this.toggle(cx);
                }
            }))
            .relative()
            .flex_1()
            .min_h_0()
            .children(nothing.map(|text| {
                div()
                    .debug_selector(|| "startup-empty".into())
                    .p_4()
                    .child(text)
            }))
            .child(rows)
            // Shows where the list is. The wheel and the keys move it.
            .children(thumb.map(|thumb| {
                div()
                    .absolute()
                    .right(px(3.0))
                    .top(px(thumb.top))
                    .h(px(thumb.height))
                    .w(SCROLLBAR_WIDTH - px(6.0))
                    .rounded(px(3.0))
                    .bg(theme.muted)
                    .opacity(0.6)
            }))
    }

    fn render_line(
        &mut self,
        line: usize,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let selected = self.selected_line() == Some(line);
        let count = self.lines.len();
        let row = self.row(line)?;
        let cells = row.cells();
        let key = row.entry.key.clone();
        let is_off = row.entry.switch != Some(Switch::On);
        let icon = match &row.entry.file {
            // Windows may ask another computer for the icon that a link names.
            StartupFile::Found(path) if is_link(path) => None,
            StartupFile::Found(path) => self.icons.borrow_mut().get(&row.folded.app, path),
            // Nothing to read, or too far away to read it only for its icon.
            StartupFile::Missing(_) | StartupFile::Remote(_) => None,
        };
        let icon = div()
            .size(ICON_SIZE)
            .mr(px(6.0))
            .flex_none()
            .children(icon.map(|icon| img(icon).size_full()));
        let name = div()
            .flex()
            .items_center()
            .overflow_hidden()
            .pl_5()
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(row.name.clone()));
        let description = cells.join(", ");
        let label = text::line_label(&row.name, line + 1, count);
        let [source, file, state] = cells;
        let text = |cell: String| {
            let cell = div().px_2().truncate().text_color(theme.muted).child(cell);
            cell.into_any_element()
        };
        let state = match row.entry.switch {
            Some(switch) => self.render_switch(line, &key, &label, switch, theme, cx),
            None => text(state),
        };
        let line = columns(name, [text(source), text(file), state])
            .id(line)
            .debug_selector(|| format!("startup-row-{line}"))
            .role(Role::ListItem)
            .aria_label(label)
            .aria_description(description)
            .aria_position_in_set(line + 1)
            .aria_size_of_set(count)
            .aria_selected(selected)
            .when(selected, |line| line.aria_active_descendant())
            .h(ROW_HEIGHT)
            .when(is_off, |line| line.text_color(theme.muted))
            .relative()
            .when(selected, |line| line.bg(theme.selected).child(mark(theme)))
            .when(!selected, |line| line.hover(|line| line.bg(theme.hover)))
            .on_a11y_action(AccessibleAction::Click, {
                let (view, key) = (cx.weak_entity(), key.clone());
                move |_, window, cx| {
                    // Fails only when the view is gone.
                    let _ = view.update(cx, |this, cx| this.select(&key, window, cx));
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let key = key.clone();
                    move |this, _: &MouseDownEvent, window, cx| this.select(&key, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.select(&key, window, cx);
                    this.open_menu(event.position, window, cx);
                    // The press would give the focus back to the list.
                    window.prevent_default();
                }),
            );
        Some(line.into_any_element())
    }

    /// Shows whether the entry is on, and changes it.
    fn render_switch(
        &self,
        line: usize,
        key: &StartupKey,
        label: &str,
        switch: Switch,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_on = switch == Switch::On;
        let (track, edge, knob) = if is_on {
            (theme.accent, theme.accent, theme.on_accent)
        } else {
            (gpui::transparent_black().into(), theme.muted, theme.muted)
        };
        let key = key.clone();
        div()
            .id(("startup-switch", line))
            .debug_selector(|| format!("startup-switch-{line}"))
            .role(Role::Switch)
            .aria_label(label.to_owned())
            .aria_toggled(is_on.into())
            .h_full()
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                // The press has selected its line. If the release is on another one, the list has
                // moved in between.
                let has_moved = this.selected.as_ref() != Some(&key);
                if matches!(event, ClickEvent::Mouse(_)) && has_moved {
                    return;
                }
                // The second half of a double click would undo the first.
                if event.click_count() < 2 {
                    this.select(&key, window, cx);
                    this.switch(switch.other(), cx);
                }
            }))
            .child(
                div()
                    .flex_none()
                    .w(px(40.0))
                    .h(px(20.0))
                    .p(px(3.0))
                    .flex()
                    .items_center()
                    .when(is_on, |track| track.justify_end())
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(edge)
                    .bg(track)
                    .child(div().size(px(12.0)).rounded(px(6.0)).bg(knob)),
            )
            .child(text::switch(Some(switch)))
            .into_any_element()
    }

    /// What became of the last action, and which sources are missing in the list.
    fn render_messages(&self, theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let strip = |id: &'static str, text: String, is_problem: bool| {
            div()
                .id(id)
                .debug_selector(|| id.into())
                .role(Role::Status)
                .aria_label(text.clone())
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .pl_5()
                .pr_3()
                .py_1()
                .bg(if is_problem {
                    theme.warning
                } else {
                    theme.panel
                })
                .border_t_1()
                .border_color(theme.border)
                .child(div().flex_1().min_w_0().child(text))
        };
        let unread = (!self.unread.is_empty())
            .then(|| strip("startup-unread", text::unread(&self.unread), true).into_any_element());
        let message = self.message.as_ref().map(|message| {
            strip("startup-message", message.text.clone(), message.is_problem)
                .when(message.is_problem, |strip| {
                    strip.child(
                        button("startup-dismiss", text::DISMISS, theme)
                            .debug_selector(|| "startup-dismiss".into())
                            .flex_none()
                            .px_2()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.message = None;
                                window.focus(&this.list_focus, cx);
                                cx.notify();
                            }))
                            .child("✕"),
                    )
                })
                .into_any_element()
        });
        unread.into_iter().chain(message).collect()
    }

    fn render_menu(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let entries = menu
            .commands
            .iter()
            .enumerate()
            .map(|(position, &command)| {
                let name = self.name_of(command);
                let is_current = menu.current == Some(position);
                div()
                    .id(("startup-entry", position))
                    .debug_selector(|| format!("startup-entry-{position}"))
                    .role(Role::MenuItem)
                    .aria_label(name.clone())
                    .when(is_current, |entry| {
                        entry.bg(theme.selected).aria_active_descendant()
                    })
                    .when(!is_current, |entry| {
                        entry.hover(|entry| entry.bg(theme.hover))
                    })
                    .px_3()
                    .py_1()
                    .rounded(px(4.0))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.choose(command, window, cx)),
                    )
                    .child(name)
            });
        let panel = div()
            .id("startup-menu")
            .debug_selector(|| "startup-menu".into())
            .role(Role::Menu)
            .aria_label(text::STARTUP)
            .key_context("Menu")
            .track_focus(&self.menu_focus)
            .on_action(cx.listener(|this, _: &NextControl, _, cx| this.move_in_menu(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousControl, _, cx| {
                this.move_in_menu(false, cx);
            }))
            .on_action(cx.listener(|this, _: &Choose, window, cx| {
                let menu = this.menu.as_ref();
                let command = menu.and_then(|menu| menu.commands.get(menu.current?).copied());
                if let Some(command) = command {
                    this.choose(command, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_menu(window, cx)))
            .on_action(|_: &GoToFilter, _, _| {})
            .occlude()
            .w(px(240.0))
            .p_1()
            .rounded(px(6.0))
            .bg(theme.panel)
            .border_1()
            .border_color(theme.border)
            .children(entries);
        let close = || {
            cx.listener(|this: &mut Self, _: &MouseDownEvent, window, cx| {
                this.close_menu(window, cx);
            })
        };
        // A press anywhere else closes the menu, and does nothing more.
        let cover = div()
            .id("startup-menu-cover")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, close())
            .on_mouse_down(MouseButton::Right, close())
            .child(deferred(anchored().position(menu.position).child(panel)));
        Some(cover.into_any_element())
    }
}

#[cfg(test)]
impl StartupPage {
    pub fn texts(&self) -> Vec<[String; 4]> {
        let rows = self.lines.iter().map(|&row| &self.rows[row]);
        rows.map(|row| {
            let [source, file, state] = row.cells();
            [row.name.clone(), state, source, file]
        })
        .collect()
    }

    pub fn shown_message(&self) -> Option<(String, bool)> {
        let message = self.message.as_ref()?;
        Some((message.text.clone(), message.is_problem))
    }

    /// Whether it waits for nothing.
    pub fn is_quiet(&self) -> bool {
        self.changing.is_none() && self.reading.is_ready()
    }
}

impl Render for StartupPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window.appearance());
        let commands = self.commands();
        let can_switch = matches!(commands.first(), Some(Command::Switch(_)));
        let can_locate = commands.contains(&Command::Locate);
        // A button that goes away must not take the keys with it.
        if (!can_switch && self.toggle_focus.is_focused(window))
            || (!can_locate && self.locate_focus.is_focused(window))
        {
            self.go_to_list(window, cx);
        }
        let titles = [text::SOURCE, text::PROGRAM, text::STATE];
        let header = columns(
            div().pl_5().child(text::NAME),
            titles.map(|title| div().px_2().child(title)),
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.render_title(theme, cx))
            .child(
                header
                    .flex_none()
                    .h(HEADER_HEIGHT)
                    .text_size(px(12.0))
                    .border_b_1()
                    .border_color(theme.border)
                    .text_color(theme.muted),
            )
            .child(self.render_list(theme, cx))
            .children(self.render_messages(theme, cx))
            .child(self.render_selection(theme, cx))
            .child(render_note(theme))
            .children(self.render_menu(theme, cx))
    }
}

fn render_note(theme: Theme) -> impl IntoElement {
    div()
        .flex_none()
        .px_5()
        .py_2()
        .border_t_1()
        .border_color(theme.border)
        .text_size(px(12.0))
        .text_color(theme.muted)
        .child(text::STARTUP_NOTE)
}

/// The same widths for the header and for each line.
fn columns<E: IntoElement>(name: impl IntoElement, [source, file, state]: [E; 3]) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .pr(SCROLLBAR_WIDTH)
        .child(div().w(px(230.0)).flex_none().child(name))
        .child(div().w(px(190.0)).flex_none().child(source))
        .child(div().flex_1().min_w_0().child(file))
        .child(div().w(px(116.0)).flex_none().child(state))
}
