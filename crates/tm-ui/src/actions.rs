//! One action on a process or an app, from the key press to its result.
//!
//! Which processes it is about is settled at the press. What happens to the list after that
//! changes nothing.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use async_channel::Receiver;
use gpui::{AnyElement, AsyncApp, AsyncWindowContext, Context, Task, Window, prelude::*};
use tm_collector::{Closing, ControlError, ElevateError, Left, Priority, ProcessControl};
use tm_core::{ProcessKey, ProcessRow, Target, targets};

use crate::app::{Page, TaskManager};
use crate::control::{button, dismiss_button, elevate_button, message_strip};
use crate::format::shown_text;
use crate::table::Subject;
use crate::text;
use crate::theme::Theme;

/// An app gets this long to close by itself before the window offers to end it.
const PATIENCE: Duration = Duration::from_secs(3);
const CHECK_EVERY: Duration = Duration::from_millis(500);
/// How long the window says that an action has worked.
const GOOD_NEWS: Duration = Duration::from_secs(4);
/// So many unfinished actions wait behind the one that is shown.
const MOST_EARLIER: usize = 16;
/// A service can be stopped, but only one at a time: Windows does not go on without most of them.
const MOST_SERVICES: usize = 1;
/// Of names in a message.
const NAME_LIMIT: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// Asks the windows to close, as their close button does.
    Close,
    End,
    EndTree,
    Suspend,
    Resume,
    Prioritise(Priority),
    /// Shows the program file in Explorer.
    Locate,
}

/// Opens this program again as an administrator, with the given part of it open.
///
/// Waits for the user's answer to Windows, on a thread of its own. The error is
/// [`ElevateError::Cancelled`] if the user said no.
pub type Elevate = Arc<dyn Fn(Page) -> Result<(), ElevateError> + Send + Sync>;

/// The way to a window with administrator rights, which takes the place of this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restart {
    /// Windows asks the user.
    Asking,
    /// The user did not give those rights.
    Cancelled,
    /// Those rights could not be had.
    Failed(ElevateError),
    /// The thread for it did not start, or stopped halfway.
    Broken,
}

/// Shows a file in Explorer. Runs on a thread of its own.
pub type Locate = Arc<dyn Fn(&OsStr) -> Result<(), ControlError> + Send + Sync>;

impl Verb {
    /// Whether the user has to confirm it first.
    fn asks(self) -> bool {
        matches!(self, Self::End | Self::EndTree | Self::Suspend)
    }

    /// Whether it can take something away that others need.
    fn stops(self) -> bool {
        self.asks() || self == Self::Close
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Waits for the user to confirm.
    Asking,
    Running,
    /// Was asked to close, and did not do so in time.
    StillOpen,
    Done,
    /// What is left, and why.
    Failed(Vec<Left>),
    /// The program file could not be shown.
    NotFound(ControlError),
    /// There is nothing that may be touched: only this program, or the system itself.
    Refused,
    /// Several services at once, which is hardly ever meant. Nothing was touched.
    ManyServices,
    /// The thread for it did not start, or stopped halfway.
    Broken,
}

pub struct Action {
    /// Tells the actions apart when one is done.
    id: u64,
    pub verb: Verb,
    /// What the user pointed at.
    pub name: String,
    /// The processes it is about. For a tree, the first one is the root.
    pub keys: Vec<ProcessKey>,
    pub state: State,
    /// How many of them are services.
    pub services: usize,
    path: Option<Arc<OsStr>>,
    names: HashMap<ProcessKey, String>,
    /// Waits for the result. Dropping it stops only the waiting, never the work.
    _waiting: Task<()>,
}

impl Action {
    /// Whether the user still has to see how it stands, also when another action follows.
    fn is_unfinished(&self) -> bool {
        !matches!(
            self.state,
            State::Asking | State::Done | State::Refused | State::ManyServices
        )
    }

    /// Whether it could go on in a program with administrator rights.
    pub fn needs_rights(&self) -> bool {
        let State::Failed(left) = &self.state else {
            return false;
        };
        left.iter()
            .any(|left| left.error == ControlError::NeedsAdministrator)
    }

    pub fn name_of(&self, key: ProcessKey) -> String {
        match self.names.get(&key) {
            Some(name) => format!("{name} ({})", key.pid),
            // Started after the press.
            None => format!("PID {}", key.pid),
        }
    }
}

/// What came of it, as far as the thread that did it can tell.
enum Outcome {
    /// The windows were asked. Whether they close, only time will tell.
    Asked,
    /// There is nothing to ask, so all that is left is to end the processes.
    NoWindow,
    Finished(Vec<Left>),
    /// The file could not be shown.
    NotFound(ControlError),
}

impl TaskManager {
    /// Starts an action on `subject`, or asks first if it can cost the user something.
    pub(crate) fn act(
        &mut self,
        verb: Verb,
        subject: &Subject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = match (verb, &subject.target) {
            (Verb::EndTree, Target::Process(root)) => &Target::Tree(*root),
            (_, target) => target,
        };
        let rows = self.table.rows();
        let keys = targets(rows, target, std::process::id());
        let is_service = |row: &&ProcessRow| row.is_service && keys.contains(&row.key);
        let services = rows.iter().filter(is_service).count();
        // Without its root, a tree is several trees.
        let has_root = !matches!(target, Target::Tree(root) if keys.first() != Some(root));
        let names = rows
            .iter()
            .filter(|row| keys.contains(&row.key))
            .map(|row| (row.key, shown_text(&row.name, NAME_LIMIT)))
            .collect();
        let state = if verb == Verb::Locate {
            State::Running
        } else if keys.is_empty() || !has_root {
            State::Refused
        } else if verb.stops() && services > MOST_SERVICES {
            State::ManyServices
        } else if verb.asks() {
            State::Asking
        } else {
            State::Running
        };
        // A held key says the same again and again.
        let is_same = |old: &Action| {
            (old.verb, &old.state, &old.keys) == (verb, &State::Running, &keys)
                && verb != Verb::Locate
        };
        if self.action.iter().chain(&self.earlier).any(is_same) {
            return;
        }
        self.last_action += 1;
        let action = Action {
            id: self.last_action,
            verb,
            name: subject.name.clone(),
            path: subject.path.clone(),
            keys,
            services,
            state,
            names,
            _waiting: Task::ready(()),
        };
        self.show(action);
        self.follow_state(window, cx);
        // Shows nothing unless it fails, so it must not hide what is there.
        if verb == Verb::Locate
            && let Some(earlier) = self.earlier.pop()
        {
            self.earlier.extend(self.action.replace(earlier));
        }
    }

    /// Puts an action in front of the others. Those that are not finished come back after it.
    fn show(&mut self, action: Action) {
        let before = self.action.replace(action);
        self.earlier.extend(before.filter(Action::is_unfinished));
        if self.earlier.len() > MOST_EARLIER {
            self.earlier.remove(0);
        }
    }

    /// Goes back to the last action that is not finished, if there is one.
    fn show_earlier(&mut self, cx: &mut Context<Self>) {
        self.action = self.earlier.pop();
        cx.notify();
    }

    /// The user said yes.
    pub(crate) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = &mut self.action
            && action.state == State::Asking
        {
            window.focus(&self.list_focus, cx);
            action.state = State::Running;
            self.follow_state(window, cx);
        }
    }

    /// The user said no, or has read the message.
    pub(crate) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_earlier(cx);
        window.focus(&self.list_focus, cx);
    }

    /// Asks whether to end what did not close.
    fn force(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = &mut self.action
            && action.state == State::StillOpen
        {
            action.verb = Verb::End;
            action.state = State::Asking;
            self.follow_state(window, cx);
        }
    }

    /// Opens a new window that has administrator rights, and closes this one. If the user says no,
    /// this one stays as it is.
    pub(crate) fn restart_elevated(&mut self, cx: &mut Context<Self>) {
        // A second press would make Windows ask twice.
        if self.restart == Some(Restart::Asking) {
            return;
        }
        let (Some(elevate), page) = (self.elevate.clone(), self.page) else {
            return;
        };
        self.restart = Some(Restart::Asking);
        cx.notify();
        let restarted = away(move || elevate(page));
        self.restarting = cx.spawn(async move |this, cx| {
            let restart = match restarted.recv().await {
                Ok(Ok(())) => {
                    cx.update(|cx| cx.quit());
                    return;
                }
                Ok(Err(ElevateError::Cancelled)) => Restart::Cancelled,
                Ok(Err(error)) => Restart::Failed(error),
                Err(_) => Restart::Broken,
            };
            let is_over = restart == Restart::Cancelled;
            let show = |restart, cx: &mut AsyncApp| {
                // Fails only when the window is gone.
                let _ = this.update(cx, |this, cx| {
                    this.restart = restart;
                    cx.notify();
                });
            };
            show(Some(restart), cx);
            if is_over {
                cx.background_executor().timer(GOOD_NEWS).await;
                show(None, cx);
            }
        });
    }

    /// The line at the bottom about the way to administrator rights.
    pub(crate) fn render_restart(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let restart = self.restart.as_ref()?;
        let is_problem = matches!(restart, Restart::Failed(_) | Restart::Broken);
        let strip = message_strip("restart", text::restart(restart), is_problem, theme);
        Some(strip.when(is_problem, |strip| {
            strip.child(
                dismiss_button("restart-dismiss", theme).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.restart = None;
                        window.focus(&this.list_focus, cx);
                        cx.notify();
                    },
                )),
            )
        }))
    }

    /// Does what a new state of the action needs.
    fn follow_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(action) = &mut self.action else {
            return;
        };
        let id = action.id;
        match action.state {
            // Enter must not stop a service that somebody else needs.
            State::Asking if action.services > 0 => window.focus(&self.question.no, cx),
            State::Asking => window.focus(&self.question.yes, cx),
            State::Running => {
                let (control, verb) = (self.control.clone(), action.verb);
                let (keys, all) = (action.keys.clone(), action.keys.clone());
                let watching = control.clone();
                let work = match (verb, action.path.clone()) {
                    (Verb::Locate, path) => {
                        let locate = self.locate.clone();
                        away(move || match path.map(|path| locate(&path)) {
                            Some(Err(error)) => Outcome::NotFound(error),
                            _ => Outcome::Finished(Vec::new()),
                        })
                    }
                    _ => away(move || perform(&*control, verb, &all)),
                };
                action._waiting = cx.spawn_in(window, async move |this, cx| {
                    let after = match work.recv().await {
                        Ok(Outcome::Asked) => watch_closing(watching, keys, cx).await,
                        Ok(Outcome::NoWindow) => After::Ask,
                        Ok(Outcome::Finished(left)) if left.is_empty() => After::Is(State::Done),
                        Ok(Outcome::Finished(left)) => After::Is(State::Failed(left)),
                        Ok(Outcome::NotFound(error)) => After::Is(State::NotFound(error)),
                        Err(_) => After::Is(State::Broken),
                    };
                    // Fails only when the window is gone.
                    let _ =
                        this.update_in(cx, |this, window, cx| this.finish(id, after, window, cx));
                });
            }
            State::Done => {
                action._waiting = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(GOOD_NEWS).await;
                    // Fails only when the window is gone.
                    let _ = this.update(cx, |this, cx| {
                        // Another action may have taken its place.
                        if this.action.as_ref().is_some_and(|action| action.id == id) {
                            this.show_earlier(cx);
                        }
                    });
                });
            }
            State::StillOpen
            | State::Failed(_)
            | State::NotFound(_)
            | State::Refused
            | State::ManyServices
            | State::Broken => {}
        }
    }

    fn finish(&mut self, id: u64, after: After, window: &mut Window, cx: &mut Context<Self>) {
        let is_in_front = self.action.as_ref().is_some_and(|action| action.id == id);
        let is_seen = is_in_front && self.page != Page::Startup;
        let mut all = self.action.iter_mut().chain(&mut self.earlier);
        let Some(action) = all.find(|action| action.id == id) else {
            return;
        };
        action.state = match after {
            After::Is(state) => state,
            After::StillOpen(keys) => {
                action.keys = keys;
                State::StillOpen
            }
            // A question that comes up out of nowhere could get an answer meant for the list.
            After::Ask if !is_seen => State::StillOpen,
            After::Ask => {
                action.verb = Verb::End;
                State::Asking
            }
        };
        if is_in_front {
            // Runs inside the task that this replaces, as the last thing that it does.
            self.follow_state(window, cx);
        } else {
            self.earlier.retain(Action::is_unfinished);
        }
    }

    /// The line below the table about the last action.
    pub(crate) fn render_action(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let action = self.action.as_ref()?;
        let message = text::action(action)?;
        let is_problem = !matches!(action.state, State::Running | State::Done);
        let force = (action.state == State::StillOpen).then(|| {
            button("force", text::FORCE, theme)
                .debug_selector(|| "force".into())
                .flex_none()
                .px_3()
                .border_color(theme.border)
                .on_click(cx.listener(|this, _, window, cx| this.force(window, cx)))
                .child(text::FORCE)
        });
        let can_elevate = self.elevate.is_some() && action.needs_rights();
        let elevate = can_elevate.then(|| {
            elevate_button("elevate", theme)
                .on_click(cx.listener(|this, _, _, cx| this.restart_elevated(cx)))
        });
        let strip = message_strip("action", message, is_problem, theme)
            .children(force)
            .children(elevate)
            .when(is_problem, |strip| {
                strip.child(
                    dismiss_button("dismiss", theme)
                        .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
                )
            });
        Some(strip.into_any_element())
    }
}

/// The next state of an action.
enum After {
    Is(State),
    /// These are still running.
    StillOpen(Vec<ProcessKey>),
    /// Whether to end the processes instead.
    Ask,
}

/// Waits until every process has ended, or until the patience is over.
async fn watch_closing(
    control: Arc<dyn ProcessControl>,
    mut keys: Vec<ProcessKey>,
    cx: &AsyncWindowContext,
) -> After {
    let mut waited = Duration::ZERO;
    while waited < PATIENCE {
        cx.background_executor().timer(CHECK_EVERY).await;
        waited += CHECK_EVERY;
        let control = control.clone();
        let running = away(move || {
            keys.retain(|&key| control.is_running(key));
            keys
        });
        match running.recv().await {
            Ok(running) => keys = running,
            Err(_) => return After::Is(State::Broken),
        }
        if keys.is_empty() {
            return After::Is(State::Done);
        }
    }
    After::StillOpen(keys)
}

/// Does the work on a thread of its own: Windows may take its time, and other actions must not
/// have to wait for this one. The receiver fails if the thread does not start or stops halfway.
pub fn away<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (done, result) = async_channel::bounded(1);
    // Not starting drops `done`, which the receiver notices.
    let _ = thread::Builder::new().name("action".into()).spawn(move || {
        // Fails only when nobody waits any more.
        let _ = done.try_send(work());
    });
    result
}

fn perform(control: &dyn ProcessControl, verb: Verb, keys: &[ProcessKey]) -> Outcome {
    match verb {
        Verb::Close => close(control, keys),
        Verb::EndTree => Outcome::Finished(match keys.first() {
            Some(&root) => control.terminate_tree(root, &[std::process::id()]),
            None => Vec::new(),
        }),
        Verb::End => each(keys, |key| match control.terminate(key) {
            // It is gone, whoever did it.
            Err(ControlError::Gone) => Ok(()),
            result => result,
        }),
        Verb::Suspend => each(keys, |key| control.suspend(key)),
        Verb::Resume => each(keys, |key| control.resume(key)),
        Verb::Prioritise(priority) => each(keys, |key| control.set_priority(key, priority)),
        Verb::Locate => Outcome::Finished(Vec::new()),
    }
}

fn each(keys: &[ProcessKey], act: impl Fn(ProcessKey) -> Result<(), ControlError>) -> Outcome {
    let left = keys.iter().filter_map(|&key| {
        let error = act(key).err()?;
        Some(Left { key, error })
    });
    Outcome::Finished(left.collect())
}

/// One window is enough: the other processes of an app usually end with the one that has it.
fn close(control: &dyn ProcessControl, keys: &[ProcessKey]) -> Outcome {
    let (mut asked, mut without_window) = (false, false);
    let mut left = Vec::new();
    for &key in keys {
        match control.close(key) {
            Ok(Closing::Asked) => asked = true,
            Ok(Closing::NoWindow) => without_window = true,
            Err(ControlError::Gone) => {}
            Err(error) => left.push(Left { key, error }),
        }
    }
    if asked {
        Outcome::Asked
    } else if without_window {
        Outcome::NoWindow
    } else {
        Outcome::Finished(left)
    }
}
