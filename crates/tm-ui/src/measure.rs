//! Measures the window from the inside, then closes it. Only with the feature `measure`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use gpui::{App, Entity, Window, point, px};

use crate::app::{self, Services, TaskManager, UiError};
use crate::table::Layout;

/// Fast enough that every frame shows other lines.
const SCROLL_PER_FRAME: f32 = 90.0;

#[derive(Clone, Debug, Default)]
pub struct Measured {
    /// When the first frame with processes in it was done.
    pub list_shown: Option<SystemTime>,
    /// From each frame to the next one, while the list scrolled.
    pub frames: Vec<Duration>,
}

/// Shows the window until the list is there and has scrolled for `scroll`.
///
/// # Errors
///
/// As [`run`](crate::run).
pub fn run_measured(services: Services, scroll: Duration) -> Result<Measured, UiError> {
    let measured = Rc::new(RefCell::new(Measured::default()));
    let results = measured.clone();
    app::start(services, move |view, window, _| {
        wait_for_list(view.clone(), results, scroll, window);
    })?;
    Ok(measured.take())
}

fn wait_for_list(
    view: Entity<TaskManager>,
    results: Rc<RefCell<Measured>>,
    scroll: Duration,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        if view.read(cx).table.lines().is_empty() {
            wait_for_list(view, results, scroll, window);
            return;
        }
        // The lines are known, but the frame with them comes only now.
        window.on_next_frame(move |window, cx| {
            results.borrow_mut().list_shown = Some(SystemTime::now());
            view.update(cx, |view, cx| {
                view.table.set_layout(Layout::Flat);
                cx.notify();
            });
            let start = Instant::now();
            keep_scrolling(view, results, start + scroll, start, window, cx);
        });
    });
}

fn keep_scrolling(
    view: Entity<TaskManager>,
    results: Rc<RefCell<Measured>>,
    end: Instant,
    previous: Instant,
    window: &mut Window,
    cx: &mut App,
) {
    if Instant::now() >= end {
        window.remove_window();
        return;
    }
    view.update(cx, |view, cx| {
        let handle = view.scroll.0.borrow().base_handle.clone();
        let next = handle.offset().y - px(SCROLL_PER_FRAME);
        // Starts again at the top.
        let at_end = next < -handle.max_offset().y;
        handle.set_offset(point(px(0.0), if at_end { px(0.0) } else { next }));
        cx.notify();
    });
    window.on_next_frame(move |window, cx| {
        let now = Instant::now();
        results.borrow_mut().frames.push(now - previous);
        keep_scrolling(view, results, end, now, window, cx);
    });
}
