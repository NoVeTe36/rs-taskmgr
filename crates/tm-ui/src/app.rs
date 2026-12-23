use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, IntoElement, Render, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, size,
};
use tm_collector::{Collector, OpenSource, Pace, ProcessDetails};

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
    Collector(#[source] std::io::Error),
}

/// Shows the window, and returns once it is closed.
///
/// # Errors
///
/// If the window or the sampling thread cannot be started.
pub fn run(services: Services) -> Result<(), UiError> {
    let (woken, wakes) = async_channel::bounded(1);
    // A wake that is still waiting to be read serves for this one too.
    let notify = Box::new(move || {
        let _ = woken.try_send(());
    });
    let pace = Pace::Every(Duration::from_secs(2));
    let collector =
        Collector::start(services.open_source, pace, notify).map_err(UiError::Collector)?;

    let failure = Rc::new(RefCell::new(None));
    let failed = failure.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1000.0), px(680.0)),
                cx,
            ))),
            window_min_size: Some(size(px(720.0), px(420.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("rs-taskmgr".into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let opening = cx.open_window(options, |_, cx| {
            cx.new(|cx| TaskManager::new(collector, wakes, cx))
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

struct TaskManager {
    collector: Collector,
    /// Ends with the view.
    _listening: Task<()>,
}

impl TaskManager {
    fn new(
        collector: Collector,
        wakes: async_channel::Receiver<()>,
        cx: &mut Context<Self>,
    ) -> Self {
        let listening = cx.spawn(async move |this, cx| {
            while wakes.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        Self {
            collector,
            _listening: listening,
        }
    }
}

impl Render for TaskManager {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let count = self
            .collector
            .latest()
            .map_or(0, |latest| latest.processes.len());
        div().size_full().child(format!("{count} tiến trình"))
    }
}
