//! The column at the left, from page to page.

use gpui::{
    AnyElement, Context, Div, IntoElement, Pixels, Role, Stateful, Window, div, prelude::*, px,
};

use crate::app::{Page, TaskManager};
use crate::control::{Glyph, button, glyph, mark};
use crate::text;
use crate::theme::Theme;

const OPEN_WIDTH: Pixels = px(252.0);
const CLOSED_WIDTH: Pixels = px(52.0);
/// Narrower windows need the room for the page.
const ROOM_FOR_NAMES: Pixels = px(960.0);

/// Whether the window is wide enough for the names of the pages.
pub(crate) fn has_room(window: &Window) -> bool {
    window.viewport_size().width >= ROOM_FOR_NAMES
}

impl TaskManager {
    fn has_open_nav(&self, window: &Window) -> bool {
        has_room(window) && self.nav_open
    }

    pub(crate) fn nav_width(&self, window: &Window) -> Pixels {
        if self.has_open_nav(window) {
            OPEN_WIDTH
        } else {
            CLOSED_WIDTH
        }
    }

    pub(crate) fn render_nav(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_open = self.has_open_nav(window);
        let pages = [Page::Processes, Page::Performance, Page::Startup].map(|page| {
            let name = text::page(page);
            let chosen = self.page == page;
            let picture = match page {
                Page::Processes => Glyph::ViewAll,
                Page::Performance => Glyph::Diagnostic,
                Page::Startup => Glyph::Power,
            };
            button(name, name, theme)
                .debug_selector(|| format!("page-{page:?}"))
                .aria_toggled(chosen.into())
                .relative()
                .flex()
                .items_center()
                .gap_4()
                .h(px(40.0))
                .pl(px(11.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .when(chosen, |button| {
                    button.bg(theme.selected).child(mark(theme))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_page(page, window, cx);
                }))
                .child(glyph(picture, 16.0))
                .when(is_open, |button| button.child(name))
        });
        let toggle = button("nav", text::NAV, theme)
            .debug_selector(|| "nav".into())
            .track_focus(&self.nav_focus)
            .aria_expanded(is_open)
            .flex()
            .items_center()
            .w(px(40.0))
            .h(px(40.0))
            .pl(px(11.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.nav_open = !this.nav_open;
                cx.notify();
            }))
            .child(glyph(Glyph::Menu, 16.0));
        div()
            .id("pages")
            .debug_selector(|| "pages".into())
            .role(Role::Navigation)
            .aria_label(text::PAGES)
            .flex_none()
            .w(self.nav_width(window))
            .flex()
            .flex_col()
            .gap_1()
            .px(px(6.0))
            .py_1()
            .when(has_room(window), |nav| nav.child(toggle))
            .children(pages)
            .child(div().flex_1())
            .child(self.render_rights(is_open, theme, cx))
    }

    /// At the bottom: the way to administrator rights, or that they are there.
    fn render_rights(&self, is_open: bool, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let look = |line: Stateful<Div>, name: &'static str| {
            line.flex()
                .flex_none()
                .items_center()
                .gap_4()
                .h(px(40.0))
                .pl(px(11.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(glyph(Glyph::Admin, 16.0))
                .when(is_open, |line| line.child(name))
        };
        if self.elevate.is_none() {
            let line = div()
                .id("is-elevated")
                .debug_selector(|| "is-elevated".into())
                .role(Role::Status)
                .aria_label(text::IS_ELEVATED)
                .border_1()
                .border_color(gpui::transparent_black())
                .text_color(theme.muted);
            return look(line, text::IS_ELEVATED).into_any_element();
        }
        let restart = button("restart-elevated", text::RESTART_ELEVATED, theme)
            .debug_selector(|| "restart-elevated".into())
            .on_click(cx.listener(|this, _, _, cx| this.restart_elevated(cx)));
        look(restart, text::RIGHTS).into_any_element()
    }
}
