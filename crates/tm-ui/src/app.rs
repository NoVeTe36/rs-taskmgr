use std::cell::RefCell;
use std::error::Error;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use async_channel::Receiver;
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, IntoElement, KeyBinding, Render,
    Subscription, Task, TitlebarOptions, UniformListScrollHandle, Window, WindowBounds,
    WindowOptions, actions, div, prelude::*, px, size,
};
use tm_collector::{Collector, OpenSource, Pace, ProcessDetails};

use crate::control::button;
use crate::input::{self, Changed, TextInput};
use crate::list::{self, Grab};
use crate::table::{Layout, Table};
use crate::text;
use crate::theme::Theme;

const DEFAULT_PACE: Pace = Pace::Every(Duration::from_secs(2));

actions!(
    app,
    [NextControl, PreviousControl, GoToFilter, GoToList, Escape]
);

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextControl, None),
        KeyBinding::new("shift-tab", PreviousControl, None),
        KeyBinding::new("ctrl-f", GoToFilter, None),
        KeyBinding::new("escape", Escape, Some("TextInput")),
        KeyBinding::new("enter", GoToList, Some("TextInput")),
        KeyBinding::new("down", GoToList, Some("TextInput")),
    ]);
    input::bind_keys(cx);
    list::bind_keys(cx);
}

/// What the window needs from the platform.
pub struct Services {
    pub open_source: OpenSource,
    pub details: Arc<dyn ProcessDetails>,
}

#[derive(Debug, thiserror::Error)]
pub enum UiError {
    #[error("cannot open the window")]
    Window(#[source] Box<dyn Error + Send + Sync>),
    #[error("cannot start the sampling thread")]
    Collector(#[source] io::Error),
}

/// Shows the window, and returns once it is closed.
///
/// # Errors
///
/// If the window or the sampling thread cannot be started.
pub fn run(services: Services) -> Result<(), UiError> {
    let feed = Feed::start(services.open_source, DEFAULT_PACE).map_err(UiError::Collector)?;

    let failure = Rc::new(RefCell::new(None));
    let failed = failure.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        bind_keys(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1000.0), px(680.0)),
                cx,
            ))),
            window_min_size: Some(size(px(720.0), px(420.0))),
            titlebar: Some(TitlebarOptions {
                title: Some(text::TITLE.into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let opening = cx.open_window(options, |window, cx| {
            cx.new(|cx| TaskManager::new(feed, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                *failed.borrow_mut() = Some(error.into());
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
    match failure.take() {
        Some(error) => Err(UiError::Window(error)),
        None => Ok(()),
    }
}

/// Snapshots, and a signal for each new one.
struct Feed {
    collector: Collector,
    wakes: Receiver<()>,
}

impl Feed {
    fn start(open: OpenSource, pace: Pace) -> io::Result<Self> {
        let (woken, wakes) = async_channel::bounded(1);
        let notify = Box::new(move || {
            // A wake that is still waiting to be read serves for this one too.
            let _ = woken.try_send(());
        });
        let collector = Collector::start(open, pace, notify)?;
        Ok(Self { collector, wakes })
    }
}

pub(crate) struct TaskManager {
    collector: Collector,
    pub(crate) table: Table,
    /// The number of the snapshot in `table`. 0 before the first.
    shown: u64,
    filter: Entity<TextInput>,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) list_focus: FocusHandle,
    pub(crate) grab: Option<Grab>,
    /// Ends with the view.
    _listening: Task<()>,
    _filtering: Subscription,
    _appearance: Subscription,
}

impl TaskManager {
    fn new(feed: Feed, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Feed { collector, wakes } = feed;
        let list_focus = cx.focus_handle().tab_index(0).tab_stop(true);
        window.focus(&list_focus, cx);
        let filter = cx.new(|cx| TextInput::new(text::FILTER, cx));
        let listening = cx.spawn(async move |this, cx| {
            while wakes.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    return;
                }
            }
        });
        Self {
            collector,
            table: Table::new(),
            shown: 0,
            _filtering: cx.subscribe(&filter, |this, filter, _: &Changed, cx| {
                this.table.set_filter(&filter.read(cx).text());
                cx.notify();
            }),
            filter,
            scroll: UniformListScrollHandle::new(),
            list_focus,
            grab: None,
            _listening: listening,
            _appearance: cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(latest) = self.collector.latest()
            && latest.seq != self.shown
        {
            self.shown = latest.seq;
            self.table.show(latest);
        }
        cx.notify();
    }

    fn render_toolbar(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let layouts = [Layout::Apps, Layout::Tree, Layout::Flat].map(|layout| {
            let name = text::layout(layout);
            let chosen = self.table.layout() == layout;
            button(name, name, theme)
                .debug_selector(|| format!("layout-{layout:?}"))
                .aria_toggled(chosen.into())
                .px_3()
                .py_1()
                .when(chosen, |button| button.bg(theme.selected))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.table.set_layout(layout);
                    cx.notify();
                }))
                .child(name)
        });
        div()
            .flex()
            .items_center()
            .gap_2()
            .p_2()
            .child(div().w(px(280.0)).child(self.filter.clone()))
            .child(div().flex_1())
            .children(layouts)
    }
}

impl Render for TaskManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window.appearance());
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family("Segoe UI")
            .text_size(px(14.0))
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .on_action(cx.listener(|this, _: &GoToFilter, window, cx| {
                window.focus(&this.filter.focus_handle(cx), cx);
            }))
            .on_action(cx.listener(|this, _: &GoToList, window, cx| {
                window.focus(&this.list_focus, cx);
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                let cleared = this
                    .filter
                    .update(cx, |filter, cx| filter.clear(window, cx));
                if !cleared {
                    window.focus(&this.list_focus, cx);
                }
            }))
            .map(|view| {
                if self.shown == 0 {
                    view.child(div().p_4().child(text::LOADING))
                } else {
                    view.child(self.render_toolbar(theme, cx))
                        .child(self.render_list(theme, cx))
                }
            })
    }
}

#[cfg(test)]
mod tests;
