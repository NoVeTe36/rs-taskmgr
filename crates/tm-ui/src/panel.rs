//! The panel at the right: the selected line, a part of the machine, or the startup apps.

use gpui::{
    Context, FontWeight, IntoElement, Pixels, Role, SharedString, Stateful, Window, div, point,
    prelude::*, px,
};

use crate::app::{Escape, GoToFilter, GoToList, Page, TaskManager};
use crate::control::button;
use crate::list::{Down, First, Last, PageDown, PageUp, Up};
use crate::machine;
use crate::text;
use crate::theme::Theme;

pub const PANEL_WIDTH: Pixels = px(380.0);
/// How far an arrow key scrolls.
const STEP: Pixels = px(48.0);

impl TaskManager {
    /// Whether something is open at the right.
    pub(crate) fn has_panel(&self) -> bool {
        match self.page {
            Page::Processes => self.shows_numbers() && self.table.selected_line().is_some(),
            Page::Performance => self.shows_numbers(),
            Page::Startup => true,
        }
    }

    /// Closes what is open at the right, whatever it is.
    pub(crate) fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.table.select(None);
        self.go_to_page(Page::Processes, window, cx);
    }

    /// Before each frame: what the panel is about may have gone with the last snapshot.
    pub(crate) fn settle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Performance && self.shows_numbers() {
            let tiles = machine::tiles(self.table.system());
            if tiles.iter().all(|summary| summary.tile != self.chosen) {
                self.page = Page::Processes;
            }
        }
        // A button that goes away must not take the keys with it.
        if !self.has_panel() && self.panel_focus.contains_focused(window, cx) {
            window.focus(&self.list_focus, cx);
        }
    }

    pub(crate) fn render_panel(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !self.has_panel() {
            return None;
        }
        let (title, body): (SharedString, _) = match self.page {
            Page::Processes => {
                let line = self.table.selected_line()?;
                let name = self.table.cells(line)?.name;
                (name.into(), self.render_selected(theme, cx)?)
            }
            Page::Performance => (
                text::tile(self.chosen).into(),
                self.render_part(theme, cx).into_any_element(),
            ),
            Page::Startup => (
                text::STARTUP.into(),
                self.startup.clone().into_any_element(),
            ),
        };
        let close = button("panel-close", text::CLOSE_PANEL, theme)
            .debug_selector(|| "panel-close".into())
            .flex_none()
            .size(px(32.0))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, window, cx| this.close_panel(window, cx)))
            .child("✕");
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .h(px(48.0))
            .pl_4()
            .pr_2()
            .child(
                div()
                    .id("panel-title")
                    .role(Role::Heading)
                    .aria_label(title.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(18.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.clone()),
            )
            .child(close);
        let panel = div()
            .id("panel")
            .debug_selector(|| "panel".into())
            .role(Role::Group)
            .aria_label(title)
            // To know whether the focus is inside.
            .track_focus(&self.panel_focus)
            // The keys stay with the list, so that they still act on its selected line.
            .when(self.page == Page::Processes, |panel| {
                panel.capture_any_mouse_down(|_, window, _| window.prevent_default())
            })
            .flex_none()
            .w(PANEL_WIDTH)
            .min_h_0()
            .flex()
            .flex_col()
            .bg(theme.panel)
            .border_l_1()
            .border_color(theme.border)
            .child(head)
            .child(body);
        Some(if self.page == Page::Startup {
            self.with_startup_keys(panel, cx)
        } else {
            panel
        })
    }

    /// The keys that would otherwise go to the filter and the list of the processes.
    fn with_startup_keys(
        &self,
        panel: Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        panel
            .on_action(cx.listener(|this, _: &GoToFilter, window, cx| {
                let startup = this.startup.clone();
                startup.update(cx, |startup, cx| startup.go_to_filter(window, cx));
            }))
            .on_action(cx.listener(|this, _: &GoToList, window, cx| {
                let startup = this.startup.clone();
                startup.update(cx, |startup, cx| startup.go_to_list(window, cx));
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                let startup = this.startup.clone();
                startup.update(cx, |startup, cx| startup.escape(window, cx));
            }))
    }

    /// The part of the panel below its title. The keys scroll it once Tab has reached it.
    pub(crate) fn render_body(
        &self,
        id: &'static str,
        label: String,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        div()
            .id(id)
            .debug_selector(|| id.into())
            .role(Role::Group)
            .aria_label(label)
            .key_context("List")
            .track_focus(&self.body_focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| this.scroll_body(-STEP, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.scroll_body(STEP, cx)))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| {
                this.scroll_body(-this.body_scroll.bounds().size.height, cx);
            }))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                this.scroll_body(this.body_scroll.bounds().size.height, cx);
            }))
            .on_action(cx.listener(|this, _: &First, _, cx| {
                this.scroll_body(-this.body_scroll.max_offset().y, cx);
            }))
            .on_action(cx.listener(|this, _: &Last, _, cx| {
                this.scroll_body(this.body_scroll.max_offset().y, cx);
            }))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(move |style| style.border_color(theme.accent))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.body_scroll)
            .flex()
            .flex_col()
            .gap_3()
            .px_4()
            .pb_4()
    }

    fn scroll_body(&mut self, by: Pixels, cx: &mut Context<Self>) {
        let most = self.body_scroll.max_offset().y;
        let down = (by - self.body_scroll.offset().y).clamp(px(0.0), most);
        self.body_scroll.set_offset(point(px(0.0), -down));
        cx.notify();
    }
}

/// Names with their values, two in a row.
pub fn facts(facts: Vec<(&'static str, String)>, theme: Theme) -> impl IntoElement {
    div()
        .flex_none()
        .grid()
        .grid_cols(2)
        .gap_x_4()
        .gap_y_2()
        .children(facts.into_iter().map(|(name, value)| {
            div()
                .min_w_0()
                .child(small(name, theme))
                .child(div().text_size(px(17.0)).line_height(px(24.0)).child(value))
        }))
}

pub fn small(text: impl Into<SharedString>, theme: Theme) -> gpui::Div {
    div()
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(theme.muted)
        .child(text.into())
}
