use std::cell::RefCell;
use std::error::Error;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, IntoElement, KeyBinding, Render, Role,
    ScrollHandle, Subscription, Task, TitlebarOptions, UniformListScrollHandle, Window,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, WindowVisibility, actions, div,
    prelude::*, px, size,
};
use tm_collector::{
    Collector, OpenIcons, OpenSource, Pace, ProcessControl, ProcessDetails, SourceError,
    StartupStore,
};

use tm_core::{History, Series};

use crate::actions::{Action, Elevate, Locate, Restart, Verb};
use crate::confirm::Question;
use crate::control::{Glyph, button, choice, command, option, title_row};
use crate::details::Answer;
use crate::icons::{Found, Icons};
use crate::input::{self, Changed, TextInput};
use crate::list::{self, Grab};
use crate::menu::{self, Menu};
use crate::nav;
use crate::startup::{self, NeedsRights, OpenSettings, Refresh, StartupPage, StartupServices};
use crate::table::{Layout, Table};
use crate::text;
use crate::theme::Theme;

/// How often the user wants new numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rhythm {
    Second,
    TwoSeconds,
    Paused,
}

impl Rhythm {
    fn pace(self) -> Pace {
        match self {
            Self::Second => Pace::Every(Duration::from_secs(1)),
            Self::TwoSeconds => Pace::Every(Duration::from_secs(2)),
            Self::Paused => Pace::Paused,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Second => text::EVERY_SECOND,
            Self::TwoSeconds => text::EVERY_TWO_SECONDS,
            Self::Paused => text::PAUSED,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Processes,
    Performance,
    Startup,
}

const FIRST_RHYTHM: Rhythm = Rhythm::TwoSeconds;
/// So many rests without a new snapshot mean that the source is stuck.
const PATIENT_RESTS: u32 = 3;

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
        KeyBinding::new("escape", Escape, Some("Question")),
        KeyBinding::new("left", PreviousControl, Some("Question")),
        KeyBinding::new("right", NextControl, Some("Question")),
        KeyBinding::new("enter", GoToList, Some("TextInput")),
        KeyBinding::new("down", GoToList, Some("TextInput")),
    ]);
    input::bind_keys(cx);
    list::bind_keys(cx);
    menu::bind_keys(cx);
    startup::bind_keys(cx);
}

/// What the window needs from the platform.
pub struct Services {
    pub first_page: Page,
    pub open_source: OpenSource,
    pub open_icons: OpenIcons,
    pub platform: Platform,
    /// Whether Windows can draw its own material behind the window. The window has holes for it,
    /// which stay black in a Windows that cannot.
    pub has_mica: bool,
}

/// What the window asks for when the user does something.
pub struct Platform {
    pub details: Arc<dyn ProcessDetails>,
    pub control: Arc<dyn ProcessControl>,
    pub locate: Locate,
    pub startup: Arc<dyn StartupStore>,
    pub open_startup_settings: OpenSettings,
    /// `None` in a program that has administrator rights already.
    pub elevate: Option<Elevate>,
}

#[derive(Debug, thiserror::Error)]
pub enum UiError {
    #[error("cannot open the window")]
    Window(#[source] Box<dyn Error + Send + Sync>),
    #[error("cannot start a thread")]
    Thread(#[source] io::Error),
}

/// Shows the window, and returns once it is closed.
///
/// # Errors
///
/// If the window or the sampling thread cannot be started.
pub fn run(services: Services) -> Result<(), UiError> {
    start(services, |_, _, _| ())
}

/// Calls `opened` once, with the new window.
pub(crate) fn start(
    services: Services,
    opened: impl FnOnce(&Entity<TaskManager>, &mut Window, &mut App) + 'static,
) -> Result<(), UiError> {
    let Services {
        first_page,
        open_source,
        open_icons,
        platform,
        has_mica,
    } = services;
    let feed = Feed::start(open_source, FIRST_RHYTHM.pace()).map_err(UiError::Thread)?;

    let icons = Icons::start(open_icons).map_err(UiError::Thread)?;

    let failure = Rc::new(RefCell::new(None));
    let failed = failure.clone();
    let application = gpui_platform::application();
    #[cfg(feature = "measure")]
    crate::measure::reached("platform");
    application.run(move |cx: &mut App| {
        // GPUI has its graphics device by now.
        #[cfg(feature = "measure")]
        crate::measure::reached("graphics");
        bind_keys(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1200.0), px(720.0)),
                cx,
            ))),
            window_min_size: Some(size(px(720.0), px(420.0))),
            titlebar: Some(TitlebarOptions {
                title: Some(text::TITLE.into()),
                ..TitlebarOptions::default()
            }),
            window_background: if has_mica {
                WindowBackgroundAppearance::MicaBackdrop
            } else {
                WindowBackgroundAppearance::Opaque
            },
            ..WindowOptions::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| {
                let mut view = TaskManager::new(feed, icons, platform, window, cx);
                view.has_mica = has_mica;
                if first_page != view.page {
                    view.go_to_page(first_page, window, cx);
                }
                view
            });
            #[cfg(feature = "measure")]
            crate::measure::reached("window");
            opened(&view, window, cx);
            view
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
    pub(crate) page: Page,
    /// Whether the names of the pages are shown where there is room for them.
    pub(crate) nav_open: bool,
    pub(crate) nav_focus: FocusHandle,
    has_mica: bool,
    /// What the page about the machine shows in large.
    pub(crate) chosen: Series,
    pub(crate) cards_focus: FocusHandle,
    pub(crate) cards_scroll: ScrollHandle,
    pub(crate) part_focus: FocusHandle,
    pub(crate) part_scroll: ScrollHandle,
    startup: Entity<StartupPage>,
    collector: Collector,
    pub(crate) table: Table,
    pub(crate) history: History,
    /// When the snapshot in `table` was taken, by the clock of the source.
    pub(crate) taken: Duration,
    /// The number of the snapshot in `table`. 0 before the first.
    shown: u64,
    shown_at: Option<Instant>,
    /// Why there is no newer snapshot, if there is a reason.
    problem: Option<Arc<SourceError>>,
    pub(crate) rhythm: Rhythm,
    /// What it was before the pause.
    rhythm_before: Rhythm,
    /// Minimised windows need no numbers.
    visibility: WindowVisibility,
    /// Age of the snapshot in seconds, once it is too old.
    stale: Option<u64>,
    /// Measures `stale`. Replaced, and so started again, by each snapshot.
    aging: Task<()>,
    pub(crate) details: Arc<dyn ProcessDetails>,
    /// About the selected line, if that is a process.
    pub(crate) answer: Option<Answer>,
    pub(crate) control: Arc<dyn ProcessControl>,
    pub(crate) locate: Locate,
    pub(crate) elevate: Option<Elevate>,
    /// Not finished when another action came, from old to new.
    pub(crate) earlier: Vec<Action>,
    pub(crate) last_action: u64,
    /// How it stands with [`elevate`](Self::elevate), if the user has asked for it.
    pub(crate) restart: Option<Restart>,
    pub(crate) restarting: Task<()>,
    /// The last thing that the user did to a process.
    pub(crate) action: Option<Action>,
    pub(crate) question: Question,
    pub(crate) menu: Option<Menu>,
    pub(crate) menu_focus: FocusHandle,
    filter: Entity<TextInput>,
    /// Shared with the other pages.
    pub(crate) icons: Rc<RefCell<Icons>>,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) list_focus: FocusHandle,
    pub(crate) grab: Option<Grab>,
    /// Ends with the view.
    _listening: Task<()>,
    _reading_icons: Task<()>,
    _filtering: Subscription,
    _elevating: Subscription,
    _appearance: Subscription,
    _visibility: Subscription,
}

impl TaskManager {
    fn new(
        feed: Feed,
        (icons, found): (Icons, Receiver<Found>),
        platform: Platform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Feed { collector, wakes } = feed;
        let Platform {
            details,
            control,
            locate,
            startup,
            open_startup_settings,
            elevate,
        } = platform;
        let icons = Rc::new(RefCell::new(icons));
        let services = StartupServices {
            store: startup,
            locate: locate.clone(),
            can_elevate: elevate.is_some(),
            open_settings: open_startup_settings,
        };
        let startup = cx.new(|cx| StartupPage::new(services, icons.clone(), cx));
        let elevating = cx.subscribe(&startup, |this, _, _: &NeedsRights, cx| {
            this.restart_elevated(cx);
        });
        let list_focus = cx.focus_handle().tab_index(0).tab_stop(true);
        window.focus(&list_focus, cx);
        let filter = cx.new(|cx| TextInput::new(text::FILTER, cx));
        let this = cx.weak_entity();
        let listening = cx.spawn(async move |this, cx| {
            while wakes.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    return;
                }
            }
        });
        let reading_icons = cx.spawn(async move |this, cx| {
            while let Ok(first) = found.recv().await {
                let shown = this.update(cx, |this, cx| {
                    // All that are here by now, for one frame.
                    for icon in
                        std::iter::once(first).chain(std::iter::from_fn(|| found.try_recv().ok()))
                    {
                        let gone = this.icons.borrow_mut().keep(icon);
                        for gone in gone {
                            cx.drop_image(gone, None);
                        }
                    }
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        });
        Self {
            page: Page::Processes,
            nav_open: true,
            nav_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            has_mica: false,
            chosen: Series::Cpu,
            cards_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            cards_scroll: ScrollHandle::new(),
            part_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            part_scroll: ScrollHandle::new(),
            startup,
            collector,
            table: Table::new(),
            history: History::default(),
            taken: Duration::ZERO,
            shown: 0,
            shown_at: None,
            details,
            answer: None,
            control,
            locate,
            elevate,
            earlier: Vec::new(),
            last_action: 0,
            restart: None,
            restarting: Task::ready(()),
            action: None,
            question: Question::new(cx),
            menu: None,
            menu_focus: cx.focus_handle(),
            problem: None,
            rhythm: FIRST_RHYTHM,
            rhythm_before: FIRST_RHYTHM,
            visibility: WindowVisibility::Visible,
            stale: None,
            aging: Task::ready(()),
            _filtering: cx.subscribe(&filter, |this, filter, _: &Changed, cx| {
                this.table.set_filter(&filter.read(cx).text());
                cx.notify();
            }),
            filter,
            icons,
            scroll: UniformListScrollHandle::new(),
            list_focus,
            grab: None,
            _listening: listening,
            _reading_icons: reading_icons,
            _elevating: elevating,
            _appearance: cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            _visibility: window.observe_window_visibility(move |visibility, _, cx| {
                // Fails only when the view is gone.
                let _ = this.update(cx, |this, cx| {
                    this.visibility = visibility;
                    this.apply_pace(cx);
                });
            }),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(latest) = self.collector.latest()
            && latest.seq != self.shown
        {
            self.shown = latest.seq;
            self.shown_at = Some(cx.background_executor().now());
            self.stale = None;
            self.taken = latest.at;
            self.history.push(latest.at, &latest.system);
            self.table.show(latest);
            self.watch_age(cx);
        }
        self.problem = self.collector.error();
        if self.shows_numbers() {
            cx.notify();
        }
    }

    pub(crate) fn go_to_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.menu = None;
        self.apply_pace(cx);
        if page != Page::Startup {
            self.startup.update(cx, |startup, _| startup.close());
        }
        match page {
            Page::Processes => window.focus(&self.list_focus, cx),
            Page::Performance => window.focus(&self.cards_focus, cx),
            Page::Startup => self
                .startup
                .update(cx, |startup, cx| startup.open(window, cx)),
        }
        cx.notify();
    }

    /// Gives the keys to the page.
    pub(crate) fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.page {
            Page::Processes => window.focus(&self.list_focus, cx),
            Page::Performance => window.focus(&self.cards_focus, cx),
            Page::Startup => self
                .startup
                .update(cx, |startup, cx| startup.go_to_list(window, cx)),
        }
    }

    pub(crate) fn set_rhythm(&mut self, rhythm: Rhythm, cx: &mut Context<Self>) {
        if self.rhythm != Rhythm::Paused {
            self.rhythm_before = self.rhythm;
        }
        self.rhythm = rhythm;
        self.apply_pace(cx);
        cx.notify();
    }

    /// Whether the page is about processes or the machine.
    fn shows_numbers(&self) -> bool {
        self.page != Page::Startup
    }

    fn pace(&self) -> Pace {
        // Numbers that nobody sees cost as much as others.
        if self.visibility.is_visible() && self.shows_numbers() {
            self.rhythm.pace()
        } else {
            Pace::Paused
        }
    }

    fn apply_pace(&mut self, cx: &mut Context<Self>) {
        self.collector.set_pace(self.pace());
        self.watch_age(cx);
    }

    /// Shows the age of the snapshot once it is too old. Nothing wakes up before that.
    fn watch_age(&mut self, cx: &mut Context<Self>) {
        if self.rhythm == Rhythm::Paused {
            self.stale = None;
        }
        let (Pace::Every(rest), Some(since)) = (self.pace(), self.shown_at) else {
            self.aging = Task::ready(());
            return;
        };
        // A source that was already stuck gets no new time to prove itself.
        let mut wait = if self.stale.is_some() {
            Duration::ZERO
        } else {
            rest * PATIENT_RESTS
        };
        self.aging = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(wait).await;
                wait = Duration::from_secs(1);
                let age = cx.background_executor().now() - since;
                let shown = this.update(cx, |this, cx| {
                    this.stale = Some(age.as_secs());
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        });
    }

    /// What is wrong with the numbers in the table.
    pub(crate) fn render_warning(&self, theme: Theme) -> Option<impl IntoElement + use<>> {
        let problem = self.problem.as_deref().map(text::problem);
        let warning: Vec<_> = problem
            .into_iter()
            .chain(self.stale.map(text::stale))
            .collect();
        (!warning.is_empty()).then(|| {
            div()
                .id("warning")
                .debug_selector(|| "warning".into())
                .role(Role::Status)
                .aria_label(warning.join(" "))
                .px_5()
                .py_1()
                .bg(theme.warning)
                .child(warning.join(" "))
        })
    }

    /// Why the numbers stand still, for the page without the buttons that say so.
    fn render_pause(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        (self.rhythm == Rhythm::Paused).then(|| {
            div()
                .id("paused")
                .debug_selector(|| "paused".into())
                .role(Role::Status)
                .aria_label(text::IS_PAUSED)
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px_5()
                .py_1()
                .bg(theme.warning)
                .child(text::IS_PAUSED)
                .child(
                    button("go-on", text::GO_ON, theme)
                        .debug_selector(|| "go-on".into())
                        .px_3()
                        .border_color(theme.border)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_rhythm(this.rhythm_before, cx);
                            // The button is gone.
                            window.focus(&this.list_focus, cx);
                        }))
                        .child(text::GO_ON),
                )
        })
    }

    fn render_title(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let layouts = [Layout::Apps, Layout::Tree, Layout::Flat].map(|layout| {
            option(text::layout(layout), self.table.layout() == layout, theme)
                .debug_selector(|| format!("layout-{layout:?}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.table.set_layout(layout);
                    cx.notify();
                }))
        });
        let subject = self.table.subject();
        let has_path = subject.as_ref().is_some_and(|one| one.path.is_some());
        // Always there, so that the table stays where it is when a line is selected.
        let act = |id, picture, verb, is_possible: bool, why_not: &'static str| {
            command(id, picture, text::verb(verb), theme)
                .when(!is_possible, |button| {
                    button
                        .aria_description(why_not)
                        .text_color(theme.muted)
                        .opacity(0.5)
                        .cursor_default()
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if is_possible {
                        this.act_on_selected(verb, window, cx);
                    }
                }))
        };
        title_row(text::PROCESSES, theme)
            .child(div().w(px(250.0)).child(self.filter.clone()))
            .child(choice(layouts, theme))
            .child(act(
                "close",
                Glyph::Cancel,
                Verb::Close,
                subject.is_some(),
                text::NO_LINE_SELECTED,
            ))
            .child(act(
                "locate",
                Glyph::FolderOpen,
                Verb::Locate,
                has_path,
                text::NO_PATH,
            ))
    }

    /// The page, without the column at the left.
    fn render_page(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let page = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(theme.background)
            .border_t_1()
            .border_l_1()
            .border_color(theme.border)
            .rounded_tl(px(8.0));
        let page = match self.problem.as_deref() {
            _ if self.page == Page::Startup => page.child(self.startup.clone()),
            // Numbers that may be wrong are worse than none.
            Some(problem @ SourceError::Unsupported { .. }) => {
                page.child(message(text::problem(problem)))
            }
            Some(problem) if self.shown == 0 => page.child(message(text::problem(problem))),
            None if self.shown == 0 => page.child(message(text::LOADING.into())),
            _ if self.page == Page::Performance => {
                page.child(self.render_performance(theme, window, cx))
            }
            _ => page
                .child(self.render_title(theme, cx))
                .children(self.render_warning(theme))
                .children(self.render_pause(theme, cx))
                .child(self.render_list(theme, cx))
                .children(self.render_action(theme, cx))
                .child(self.render_details(theme)),
        };
        page.children(self.render_restart(theme, cx))
    }

    /// Whether the table is on the screen, and not a message in its place.
    fn shows_table(&self) -> bool {
        let is_unsupported = matches!(
            self.problem.as_deref(),
            Some(SourceError::Unsupported { .. })
        );
        self.page == Page::Processes && self.shown > 0 && !is_unsupported
    }
}

impl Render for TaskManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window.appearance());
        // The button is not there in a narrow window, and must not take the keys with it.
        if !nav::has_room(window) && self.nav_focus.is_focused(window) {
            self.focus_page(window, cx);
        }
        // Here, because everything that can change the selection ends in a new frame.
        if self.page == Page::Processes {
            self.read_details(cx);
        }
        div()
            .relative()
            .size_full()
            .flex()
            .when(!self.has_mica, |view| view.bg(theme.window))
            .text_color(theme.text)
            .font_family("Segoe UI")
            .text_size(px(14.0))
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                if this.page == Page::Startup {
                    this.startup.update(cx, |startup, cx| startup.read(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &GoToFilter, window, cx| {
                if this.page == Page::Startup {
                    this.startup
                        .update(cx, |startup, cx| startup.go_to_filter(window, cx));
                    return;
                }
                if this.page == Page::Processes {
                    window.focus(&this.filter.focus_handle(cx), cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoToList, window, cx| {
                if this.page == Page::Startup {
                    this.startup
                        .update(cx, |startup, cx| startup.go_to_list(window, cx));
                    return;
                }
                window.focus(&this.list_focus, cx);
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.page == Page::Startup {
                    this.startup
                        .update(cx, |startup, cx| startup.escape(window, cx));
                    return;
                }
                let cleared = this
                    .filter
                    .update(cx, |filter, cx| filter.clear(window, cx));
                if !cleared {
                    window.focus(&this.list_focus, cx);
                }
            }))
            .child(self.render_nav(theme, window, cx))
            .child(self.render_page(theme, window, cx))
            // These cover the whole window.
            .when(self.shows_table(), |view| {
                view.children(self.render_menu(theme, cx))
                    .children(self.render_question(theme, cx))
            })
    }
}

/// Shown in place of everything else.
fn message(text: String) -> impl IntoElement {
    div()
        .id("message")
        .debug_selector(|| "message".into())
        .role(Role::Status)
        .aria_label(text.clone())
        .p_4()
        .child(text)
}

#[cfg(test)]
mod tests;
