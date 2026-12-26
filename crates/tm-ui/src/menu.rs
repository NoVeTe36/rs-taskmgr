//! The menu of one line.

use gpui::{
    AnyElement, App, Context, KeyBinding, MouseButton, MouseDownEvent, Pixels, Point, Role, Task,
    Window, actions, anchored, deferred, div, prelude::*, px,
};
use tm_collector::{Priority, ProcessControl};
use tm_core::{ProcessKey, Target, targets};

use crate::actions::{Verb, away};
use crate::app::{Escape, GoToFilter, NextControl, PreviousControl, TaskManager};
use crate::table::Subject;
use crate::text;
use crate::theme::Theme;

actions!(menu, [Choose]);

pub fn bind_keys(cx: &mut App) {
    let context = Some("Menu");
    cx.bind_keys([
        KeyBinding::new("down", NextControl, context),
        KeyBinding::new("up", PreviousControl, context),
        KeyBinding::new("enter", Choose, context),
        KeyBinding::new("escape", Escape, context),
    ]);
}

/// An open menu. What it is about does not change with the list.
pub struct Menu {
    subject: Subject,
    /// Of all its processes, if it is the same.
    priority: Option<Priority>,
    position: Point<Pixels>,
    entries: Vec<Entry>,
    /// The entry that Enter chooses.
    current: Option<usize>,
    /// Reads `priority`. Ends with the menu.
    _reading: Task<()>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Act(Verb),
    /// Shows the priorities instead.
    Priorities,
    RestartElevated,
}

/// From the menu of Windows' own task manager, without realtime.
const PRIORITIES: [Priority; 5] = [
    Priority::High,
    Priority::AboveNormal,
    Priority::Normal,
    Priority::BelowNormal,
    Priority::Low,
];

impl Entry {
    fn name(self) -> &'static str {
        match self {
            Self::Act(Verb::Prioritise(priority)) => text::priority(priority),
            Self::Act(verb) => text::verb(verb),
            Self::Priorities => text::PRIORITIES,
            Self::RestartElevated => text::RESTART_ELEVATED,
        }
    }
}

#[cfg(test)]
impl Menu {
    pub fn names(&self) -> Vec<&'static str> {
        self.entries.iter().map(|entry| entry.name()).collect()
    }

    pub fn marked(&self) -> Vec<&'static str> {
        let marked = self.entries.iter().filter(|entry| self.is_set(**entry));
        marked.map(|entry| entry.name()).collect()
    }
}

impl Menu {
    fn show_priorities(&mut self) {
        self.entries = PRIORITIES.map(|p| Entry::Act(Verb::Prioritise(p))).into();
        self.current = None;
    }

    /// Whether the entry is how things are now.
    fn is_set(&self, entry: Entry) -> bool {
        matches!(
            entry,
            Entry::Act(Verb::Prioritise(priority)) if self.priority == Some(priority)
        )
    }
}

impl TaskManager {
    /// Opens the menu of the selected line.
    pub(crate) fn open_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(subject) = self.table.subject() else {
            return;
        };
        let mut entries = vec![Entry::Act(Verb::Close), Entry::Act(Verb::End)];
        if matches!(subject.target, Target::Process(_)) {
            entries.push(Entry::Act(Verb::EndTree));
        }
        if self.control.can_suspend() {
            entries.extend([Entry::Act(Verb::Suspend), Entry::Act(Verb::Resume)]);
        }
        entries.push(Entry::Priorities);
        if subject.path.is_some() {
            entries.push(Entry::Act(Verb::Locate));
        }
        if self.elevate.is_some() {
            entries.push(Entry::RestartElevated);
        }
        let reading = self.read_priority(&subject.target, cx);
        self.menu = Some(Menu {
            subject,
            priority: None,
            position,
            entries,
            current: None,
            _reading: reading,
        });
        window.focus(&self.menu_focus, cx);
        cx.notify();
    }

    /// The same menu, one step further.
    pub(crate) fn open_priorities(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu(position, window, cx);
        if let Some(menu) = &mut self.menu {
            menu.show_priorities();
        }
    }

    fn read_priority(&self, target: &Target, cx: &mut Context<Self>) -> Task<()> {
        let keys = targets(self.table.rows(), target, std::process::id());
        let control = self.control.clone();
        let read = away(move || common_priority(&*control, &keys));
        cx.spawn(async move |this, cx| {
            let Ok(priority) = read.recv().await else {
                return;
            };
            // Fails only when the window is gone.
            let _ = this.update(cx, |this, cx| {
                if let Some(menu) = &mut this.menu {
                    menu.priority = priority;
                    cx.notify();
                }
            });
        })
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    /// Goes to the next entry, or to the previous one, and around the ends.
    fn move_in_menu(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.menu {
            let last = menu.entries.len().saturating_sub(1);
            menu.current = Some(match (menu.current, forward) {
                (None, true) => 0,
                (Some(current), true) if current == last => 0,
                (Some(current), true) => current + 1,
                (None | Some(0), false) => last,
                (Some(current), false) => current - 1,
            });
            cx.notify();
        }
    }

    fn choose(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.menu else {
            return;
        };
        let verb = match entry {
            Entry::Act(verb) => verb,
            Entry::Priorities => {
                menu.show_priorities();
                cx.notify();
                return;
            }
            Entry::RestartElevated => {
                self.close_menu(window, cx);
                self.restart_elevated(cx);
                return;
            }
        };
        let subject = menu.subject.clone();
        self.menu = None;
        window.focus(&self.list_focus, cx);
        self.act(verb, &subject, window, cx);
    }

    pub(crate) fn render_menu(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let entries = menu.entries.iter().enumerate().map(|(position, &entry)| {
            let is_current = menu.current == Some(position);
            let is_set = menu.is_set(entry);
            let mark = if is_set { "✓ " } else { "" };
            let choose =
                cx.listener(move |this, _: &(), window, cx| this.choose(entry, window, cx));
            div()
                .id(("entry", position))
                .debug_selector(|| format!("entry-{position}"))
                .role(Role::MenuItem)
                .aria_label(entry.name())
                .when(is_set, |entry| entry.aria_toggled(true.into()))
                .when(is_current, |entry| {
                    entry.bg(theme.selected).aria_active_descendant()
                })
                .when(!is_current, |entry| {
                    entry.hover(|entry| entry.bg(theme.hover))
                })
                .px_3()
                .py_1()
                .rounded(px(4.0))
                .on_click(move |_, window, cx| choose(&(), window, cx))
                .child(format!("{mark}{}", entry.name()))
        });
        let panel = div()
            .id("menu")
            .debug_selector(|| "menu".into())
            .role(Role::Menu)
            .aria_label(menu.subject.name.clone())
            .key_context("Menu")
            .track_focus(&self.menu_focus)
            .on_action(cx.listener(|this, _: &NextControl, _, cx| this.move_in_menu(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousControl, _, cx| {
                this.move_in_menu(false, cx);
            }))
            .on_action(cx.listener(|this, _: &Choose, window, cx| {
                let menu = this.menu.as_ref();
                let entry = menu.and_then(|menu| menu.entries.get(menu.current?).copied());
                if let Some(entry) = entry {
                    this.choose(entry, window, cx);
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
        let close = cx.listener(|this, _: &MouseDownEvent, window, cx| this.close_menu(window, cx));
        let close_too =
            cx.listener(|this, _: &MouseDownEvent, window, cx| this.close_menu(window, cx));
        // A press anywhere else closes the menu, and does nothing more.
        let cover = div()
            .id("menu-cover")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, close)
            .on_mouse_down(MouseButton::Right, close_too)
            .child(deferred(anchored().position(menu.position).child(panel)));
        Some(cover.into_any_element())
    }
}

/// The priority of every process that tells, if it is the same.
fn common_priority(control: &dyn ProcessControl, keys: &[ProcessKey]) -> Option<Priority> {
    let mut known = keys.iter().filter_map(|&key| control.priority(key).ok());
    let first = known.next()??;
    known
        .all(|priority| priority == Some(first))
        .then_some(first)
}
