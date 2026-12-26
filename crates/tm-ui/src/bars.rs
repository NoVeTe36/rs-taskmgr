//! The row at the top, which is the title bar too, and the row at the bottom.

use gpui::{
    AccessibleAction, AnyElement, Context, IntoElement, Pixels, Role, Stateful, Window,
    WindowControlArea, div, prelude::*, px, rgb,
};
use tm_core::{Column, Series};

use crate::app::{Page, Rhythm, TaskManager};
use crate::control::{Glyph, button, choice, glyph, option};
use crate::format;
use crate::table::Layout;
use crate::text;
use crate::theme::Theme;

pub const TOP_HEIGHT: Pixels = px(52.0);
/// Of the buttons for the window itself.
const CONTROL_HEIGHT: Pixels = px(32.0);
const CONTROL_WIDTH: f32 = 46.0;
const CONTROLS_WIDTH: Pixels = px(3.0 * CONTROL_WIDTH);
const FILTER_WIDTH: Pixels = px(420.0);
/// Enough to move the window by.
const GRIP_WIDTH: Pixels = px(12.0);

impl TaskManager {
    pub(crate) fn render_top(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let layouts = [Layout::Apps, Layout::Tree, Layout::Flat].map(|layout| {
            option(text::layout(layout), self.table.layout() == layout, theme)
                .debug_selector(|| format!("layout-{layout:?}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.table.set_layout(layout);
                    cx.notify();
                }))
        });
        let is_startup = self.page == Page::Startup;
        let startup = button("startup", text::STARTUP, theme)
            .debug_selector(|| "startup".into())
            .aria_toggled(is_startup.into())
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .h(px(32.0))
            .px_3()
            .whitespace_nowrap()
            .when(is_startup, |button| button.bg(theme.chosen))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.page == Page::Startup {
                    this.close_panel(window, cx);
                } else {
                    this.go_to_page(Page::Startup, window, cx);
                }
            }))
            .child(glyph(Glyph::Power, 14.0))
            .child(text::STARTUP_BUTTON);
        // Beside the controls and not behind them, or Windows would move the window instead of
        // giving them the click.
        let grip = || {
            div()
                .window_control_area(WindowControlArea::Drag)
                .flex_1()
                .min_w(GRIP_WIDTH)
                .h_full()
        };
        let name = div()
            .debug_selector(|| "grip".into())
            .window_control_area(WindowControlArea::Drag)
            .flex_none()
            .h_full()
            .flex()
            .items_center()
            .gap_3()
            .pl_4()
            .child(logo(theme))
            .child(text::TITLE);
        div()
            .debug_selector(|| "top".into())
            .flex_none()
            .h(TOP_HEIGHT)
            .pr(CONTROLS_WIDTH)
            .flex()
            .items_center()
            .child(name)
            .child(grip())
            .child(
                div()
                    .debug_selector(|| "search".into())
                    .flex_shrink(1.0)
                    .min_w_0()
                    .w(FILTER_WIDTH)
                    .child(self.filter.clone()),
            )
            .child(grip())
            .child(choice(layouts, theme))
            .child(div().flex_none().w_2())
            .child(startup)
            .child(grip().flex_none())
    }

    /// The buttons for the window itself. Windows does what they are for.
    pub(crate) fn render_controls(theme: Theme, window: &Window) -> impl IntoElement + use<> {
        let control = |name: &'static str, picture, area| {
            div()
                .id(name)
                .debug_selector(|| name.into())
                .role(Role::Button)
                .aria_label(name)
                .window_control_area(area)
                .w(px(CONTROL_WIDTH))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(glyph(picture, 10.0))
        };
        let plain = |button: Stateful<gpui::Div>| button.hover(move |this| this.bg(theme.hover));
        let is_maximized = window.is_maximized();
        let (size, size_picture) = if is_maximized {
            (text::RESTORE, Glyph::Restore)
        } else {
            (text::MAXIMIZE, Glyph::Maximize)
        };
        // A click with the mouse never gets here, so a screen reader needs a way of its own.
        let click = AccessibleAction::Click;
        div()
            // The press would answer a question below.
            .occlude()
            .absolute()
            .top_0()
            .right_0()
            .h(CONTROL_HEIGHT)
            .flex()
            .child(
                plain(control(
                    text::MINIMIZE,
                    Glyph::Minimize,
                    WindowControlArea::Min,
                ))
                .on_a11y_action(click, |_, window, _| window.minimize_window()),
            )
            .child(
                plain(control(size, size_picture, WindowControlArea::Max))
                    // GPUI has no way back from there except the click.
                    .when(!is_maximized, |button| {
                        button.on_a11y_action(click, |_, window, _| window.zoom_window())
                    }),
            )
            .child(
                control(text::CLOSE_WINDOW, Glyph::Close, WindowControlArea::Close)
                    .hover(|this| this.bg(rgb(0xc42b1c)).text_color(gpui::white()))
                    .on_a11y_action(click, |_, window, _| window.remove_window()),
            )
    }

    /// Lets the window be moved while something covers the row at the top.
    pub(crate) fn render_grip() -> impl IntoElement {
        div()
            .debug_selector(|| "cover-grip".into())
            .window_control_area(WindowControlArea::Drag)
            // The press would answer the question below.
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .right(CONTROLS_WIDTH)
            .h(TOP_HEIGHT)
    }

    pub(crate) fn render_bottom(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let rhythms = [Rhythm::Second, Rhythm::TwoSeconds, Rhythm::Paused].map(|rhythm| {
            option(rhythm.name(), self.rhythm == rhythm, theme)
                .debug_selector(|| format!("rhythm-{rhythm:?}"))
                .py_0()
                .on_click(cx.listener(move |this, _, _, cx| this.set_rhythm(rhythm, cx)))
        });
        let count = (self.shown > 0).then(|| {
            let io = format::rate(self.table.io_per_sec());
            let count = text::processes(self.table.rows().len());
            format!("{count}, {} {io}", text::column(Column::Io))
        });
        div()
            .id("bottom")
            .debug_selector(|| "bottom".into())
            .role(Role::Group)
            .aria_label(text::STATUS)
            .flex_none()
            .h(px(36.0))
            .pl_4()
            .pr_2()
            .flex()
            .items_center()
            .gap_3()
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(13.0))
            .text_color(theme.muted)
            .whitespace_nowrap()
            .child(div().flex_1().min_w_0().truncate().children(count))
            .child(text::RHYTHM)
            .child(choice(rhythms, theme))
            .child(self.render_rights(theme, cx))
    }

    /// The way to administrator rights, or that they are there.
    fn render_rights(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let look = |line: Stateful<gpui::Div>, name: &'static str| {
            line.flex()
                .flex_none()
                .items_center()
                .gap_2()
                .h(px(28.0))
                .px_2()
                .child(glyph(Glyph::Admin, 14.0))
                .child(name)
                .into_any_element()
        };
        if self.elevate.is_none() {
            let line = div()
                .id("is-elevated")
                .debug_selector(|| "is-elevated".into())
                .role(Role::Status)
                .aria_label(text::IS_ELEVATED);
            return look(line, text::IS_ELEVATED);
        }
        let restart = button("restart-elevated", text::RESTART_ELEVATED, theme)
            .debug_selector(|| "restart-elevated".into())
            .text_color(theme.text)
            .on_click(cx.listener(|this, _, _, cx| this.restart_elevated(cx)));
        look(restart, text::RIGHTS)
    }
}

/// Three bars, as in the icon of the program.
fn logo(theme: Theme) -> impl IntoElement {
    let bars = [
        (8.0, Series::Cpu),
        (13.0, Series::BusiestDisk),
        (16.0, Series::Network),
    ];
    div()
        .flex_none()
        .flex()
        .items_end()
        .gap(px(2.0))
        .h(px(16.0))
        .children(bars.map(|(height, series)| {
            div()
                .w(px(4.0))
                .h(px(height))
                .rounded(px(1.0))
                .bg(theme.series(series))
        }))
}
