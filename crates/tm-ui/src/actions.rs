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
use gpui::{AnyElement, AsyncWindowContext, Context, Role, Task, Window, div, prelude::*};
use tm_collector::{Closing, ControlError, ElevateError, Left, Priority, ProcessControl};
use tm_core::{ProcessKey, Target, targets};

use crate::app::TaskManager;
use crate::control::button;
use crate::format::shown_text;
use crate::table::Subject;
use crate::text;
use crate::theme::Theme;

/// An app gets this long to close by itself before the window offers to end it.
const PATIENCE: Duration = Duration::from_secs(3);
const CHECK_EVERY: Duration = Duration::from_millis(500);
/// How long the window says that an action has worked.
const GOOD_NEWS: Duration = Duration::from_secs(4);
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

/// Gets administrator rights for one thing at a time, because this program never keeps them.
///
/// Every method waits for the user's answer to Windows, on a thread of its own.
pub trait Elevation: Send + Sync {
    /// Whether the action worked for all of the processes, at most [`MOST_ELEVATED`].
    ///
    /// # Errors
    ///
    /// [`ElevateError::Cancelled`] if the user said no.
    fn act(&self, verb: Verb, keys: &[ProcessKey]) -> Result<bool, ElevateError>;

    /// Opens a second window that has administrator rights.
    ///
    /// # Errors
    ///
    /// [`ElevateError::Cancelled`] if the user said no.
    fn restart(&self) -> Result<(), ElevateError>;
}

/// So many processes fit on a command line with room to spare.
pub const MOST_ELEVATED: usize = 64;

/// Shows a file in Explorer. Runs on a thread of its own.
pub type Locate = Arc<dyn Fn(&OsStr) -> Result<(), ControlError> + Send + Sync>;

impl Verb {
    /// Whether the user has to confirm it first.
    fn asks(self) -> bool {
        matches!(self, Self::End | Self::EndTree | Self::Suspend)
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
    /// Windows asks the user for administrator rights, and then the action runs with them.
    Elevating,
    /// The user did not give those rights.
    Cancelled,
    /// Those rights could not be had.
    NotElevated(ElevateError),
    /// Even those rights were not enough for all of them.
    StillRefused,
    /// The thread for it did not start, or stopped halfway.
    Broken,
}

impl From<ElevateError> for State {
    fn from(error: ElevateError) -> Self {
        match error {
            ElevateError::Cancelled => Self::Cancelled,
            error => Self::NotElevated(error),
        }
    }
}

pub struct Action {
    pub verb: Verb,
    /// What the user pointed at.
    pub name: String,
    /// The processes it is about. For a tree, the first one is the root.
    pub keys: Vec<ProcessKey>,
    pub state: State,
    path: Option<Arc<OsStr>>,
    names: HashMap<ProcessKey, String>,
    /// Waits for the result. Dropping it stops only the waiting, never the work.
    _waiting: Task<()>,
}

impl Action {
    /// The processes for which administrator rights could help, and the action for them.
    fn to_elevate(&self) -> Option<(Verb, Vec<ProcessKey>)> {
        let State::Failed(left) = &self.state else {
            return None;
        };
        let needing = left
            .iter()
            .filter(|left| left.error == ControlError::NeedsAdministrator);
        let keys: Vec<_> = needing.map(|left| left.key).collect();
        let root = self.keys.first();
        match self.verb {
            _ if keys.is_empty() || keys.len() > MOST_ELEVATED => None,
            Verb::EndTree if root.is_some_and(|root| keys.contains(root)) => {
                Some((Verb::EndTree, root.copied().into_iter().collect()))
            }
            // The root has ended, and these are what is left of the tree.
            Verb::EndTree => Some((Verb::End, keys)),
            verb => Some((verb, keys)),
        }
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
    /// Starts an action on `target`, or asks first if it can cost the user something.
    pub(crate) fn act(
        &mut self,
        verb: Verb,
        subject: &Subject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = &subject.target;
        let rows = self.table.rows();
        let keys = targets(rows, target, std::process::id());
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
        } else if verb.asks() {
            State::Asking
        } else {
            State::Running
        };
        self.action = Some(Action {
            verb,
            name: subject.name.clone(),
            path: subject.path.clone(),
            keys,
            state,
            names,
            _waiting: Task::ready(()),
        });
        self.follow_state(window, cx);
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
        self.action = None;
        window.focus(&self.list_focus, cx);
        cx.notify();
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

    /// Tries again as an administrator, for what was refused.
    fn elevate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = &mut self.action
            && let Some((verb, keys)) = action.to_elevate()
        {
            action.verb = verb;
            action.keys = keys;
            action.state = State::Elevating;
            self.follow_state(window, cx);
        }
    }

    /// Opens a new window that has administrator rights, and closes this one.
    pub(crate) fn restart_elevated(&mut self, cx: &mut Context<Self>) {
        let Some(elevation) = self.elevation.clone() else {
            return;
        };
        let restarted = away(move || elevation.restart());
        self.restarting = cx.spawn(async move |this, cx| {
            let state = match restarted.recv().await {
                Ok(Ok(())) => {
                    cx.update(|cx| cx.quit());
                    return;
                }
                Ok(Err(error)) => State::from(error),
                Err(_) => State::Broken,
            };
            // Fails only when the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.action = Some(Action {
                    verb: Verb::End,
                    name: text::TITLE.into(),
                    keys: Vec::new(),
                    state,
                    path: None,
                    names: HashMap::new(),
                    _waiting: Task::ready(()),
                });
                cx.notify();
            });
        });
    }

    /// Does what a new state of the action needs.
    fn follow_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(action) = &mut self.action else {
            return;
        };
        match action.state {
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
                    let _ = this.update_in(cx, |this, window, cx| this.finish(after, window, cx));
                });
            }
            State::Elevating => {
                let Some(elevation) = self.elevation.clone() else {
                    return;
                };
                let (verb, keys, all) = (action.verb, action.keys.clone(), action.keys.clone());
                let control = self.control.clone();
                let work = away(move || elevation.act(verb, &all));
                action._waiting = cx.spawn_in(window, async move |this, cx| {
                    let after = match work.recv().await {
                        Ok(Ok(true)) if verb == Verb::Close => {
                            watch_closing(control, keys, cx).await
                        }
                        Ok(Ok(true)) => After::Is(State::Done),
                        Ok(Ok(false)) => After::Is(State::StillRefused),
                        Ok(Err(error)) => After::Is(error.into()),
                        Err(_) => After::Is(State::Broken),
                    };
                    // Fails only when the window is gone.
                    let _ = this.update_in(cx, |this, window, cx| this.finish(after, window, cx));
                });
            }
            State::Done | State::Cancelled => {
                action._waiting = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(GOOD_NEWS).await;
                    // Fails only when the window is gone.
                    let _ = this.update(cx, |this, cx| {
                        this.action = None;
                        cx.notify();
                    });
                });
            }
            State::StillOpen
            | State::Failed(_)
            | State::NotFound(_)
            | State::NotElevated(_)
            | State::StillRefused
            | State::Refused
            | State::Broken => {}
        }
    }

    fn finish(&mut self, after: After, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = &mut self.action else {
            return;
        };
        action.state = match after {
            After::Is(state) => state,
            After::StillOpen(keys) => {
                action.keys = keys;
                State::StillOpen
            }
            After::Ask => {
                action.verb = Verb::End;
                State::Asking
            }
        };
        // Runs inside the task that this replaces, as the last thing that it does.
        self.follow_state(window, cx);
    }

    /// The line below the table about the last action.
    pub(crate) fn render_action(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let action = self.action.as_ref()?;
        let message = text::action(action)?;
        let is_problem = !matches!(
            action.state,
            State::Running | State::Elevating | State::Done | State::Cancelled
        );
        let force = (action.state == State::StillOpen).then(|| {
            button("force", text::FORCE, theme)
                .debug_selector(|| "force".into())
                .flex_none()
                .px_3()
                .border_color(theme.border)
                .on_click(cx.listener(|this, _, window, cx| this.force(window, cx)))
                .child(text::FORCE)
        });
        let can_elevate = self.elevation.is_some() && action.to_elevate().is_some();
        let elevate = can_elevate.then(|| {
            button("elevate", text::ELEVATE, theme)
                .debug_selector(|| "elevate".into())
                .flex_none()
                .px_3()
                .border_color(theme.border)
                .on_click(cx.listener(|this, _, window, cx| this.elevate(window, cx)))
                .child(format!("🛡 {}", text::ELEVATE))
        });
        let strip = div()
            .id("action")
            .debug_selector(|| "action".into())
            .role(Role::Status)
            .aria_label(message.clone())
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .bg(if is_problem {
                theme.warning
            } else {
                theme.panel
            })
            .border_t_1()
            .border_color(theme.border)
            .child(div().flex_1().min_w_0().child(message))
            .children(force)
            .children(elevate)
            .when(is_problem, |strip| {
                strip.child(
                    button("dismiss", text::DISMISS, theme)
                        .debug_selector(|| "dismiss".into())
                        .flex_none()
                        .px_2()
                        .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx)))
                        .child("✕"),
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
    } else if left.is_empty() && without_window {
        Outcome::NoWindow
    } else {
        Outcome::Finished(left)
    }
}
