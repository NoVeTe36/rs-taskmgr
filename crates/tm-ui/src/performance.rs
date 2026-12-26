//! The whole machine: a tile for each part at the top, and the chosen one in the panel.

use gpui::{
    ClickEvent, Context, FontWeight, IntoElement, Pixels, Role, Window, div, point, prelude::*, px,
    relative,
};
use tm_core::Series;

use crate::app::{Page, TaskManager};
use crate::chart::chart;
use crate::control::button;
use crate::machine::{self, Part, Summary, Tile};
use crate::panel::{facts, small};
use crate::text;
use crate::theme::Theme;

/// Of the large chart, and of each one if there are several.
const CHART_HEIGHTS: (f32, f32) = (190.0, 110.0);
/// Lower windows need the room for the list.
const ROOM_FOR_CHARTS: Pixels = px(540.0);
/// So many processors in a row still have room for `100%`.
const CORES_IN_A_ROW: u16 = 8;

impl TaskManager {
    pub(crate) fn render_tiles(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let has_charts = window.viewport_size().height >= ROOM_FOR_CHARTS;
        let tiles = machine::tiles(self.table.system());
        let tiles: Vec<_> = tiles
            .into_iter()
            .map(|summary| {
                let tile = self.render_tile(summary, has_charts, theme, cx);
                tile.into_any_element()
            })
            .collect();
        div()
            .id("tiles")
            .role(Role::Group)
            .aria_label(text::WHOLE_MACHINE)
            .flex_none()
            .flex()
            .gap_2()
            .px_3()
            .pt_1()
            .pb(px(10.0))
            .children(tiles)
    }

    fn render_tile(
        &self,
        summary: Summary,
        has_chart: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Summary { tile, value, note } = summary;
        let is_open = self.page == Page::Performance && self.chosen == tile;
        let series = tile.series();
        let color = theme.series(series);
        let name = text::tile(tile);
        let line = chart(
            self.history.points(series, self.taken),
            self.top_of(series),
            color,
            None,
        );
        button(("tile", tile as usize), name, theme)
            .debug_selector(|| format!("tile-{tile:?}"))
            // Not in the name: a screen reader would say it again with every snapshot.
            .aria_description(format!("{value} {note}").trim_end().to_owned())
            .aria_toggled(is_open.into())
            .flex_1()
            .min_w_0()
            .h(px(if has_chart { 108.0 } else { 60.0 }))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(8.0))
            .bg(theme.background)
            .border_color(theme.border)
            .when(is_open, |tile| tile.bg(theme.chosen).border_color(color))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.toggle_part(tile, event, window, cx);
            }))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .pt_2()
                    .whitespace_nowrap()
                    .child(div().flex_none().size(px(8.0)).rounded(px(4.0)).bg(color))
                    .child(small(name, theme).flex_none())
                    .child(small(note, theme).ml_auto().min_w_0().truncate()),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(10.0))
                    .text_size(px(20.0))
                    .line_height(px(26.0))
                    .whitespace_nowrap()
                    .child(value),
            )
            .when(has_chart, |button| {
                button.child(
                    div()
                        .debug_selector(|| format!("chart-{tile:?}"))
                        .flex_1()
                        .min_h_0()
                        .mt_1()
                        .child(line),
                )
            })
    }

    /// Percentages always have the same scale. The network has no end, so its peak is the scale.
    fn top_of(&self, series: Series) -> f32 {
        match series {
            Series::Network => self.history.largest(series, self.taken),
            Series::Cpu
            | Series::Memory
            | Series::Disk(_)
            | Series::BusiestDisk
            | Series::Gpu(_)
            | Series::BusiestGpu => 100.0,
        }
    }

    fn toggle_part(
        &mut self,
        tile: Tile,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page == Page::Performance && self.chosen == tile {
            self.close_panel(window, cx);
            return;
        }
        self.chosen = tile;
        self.body_scroll.set_offset(point(px(0.0), px(0.0)));
        if matches!(event, ClickEvent::Keyboard(_)) {
            // The same key closes it again.
            self.set_page(Page::Performance, cx);
            cx.notify();
        } else {
            self.go_to_page(Page::Performance, window, cx);
        }
    }

    /// The chosen part. Each disk and each graphics adapter has a chart of its own.
    pub(crate) fn render_part(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let system = self.table.system();
        let count = self.table.rows().len();
        let parts: Vec<_> = self
            .chosen
            .all(system)
            .into_iter()
            .filter_map(|series| {
                let part = machine::part(series, system, &self.history, self.taken, count)?;
                Some((series, part))
            })
            .collect();
        let spoken = parts.iter().map(|(_, part)| {
            let facts = part
                .facts
                .iter()
                .map(|(name, value)| format!("{name} {value}"));
            format!("{}: {}", part.name, facts.collect::<Vec<_>>().join(", "))
        });
        let label = spoken.collect::<Vec<_>>().join("; ");
        let are_several = parts.len() > 1;
        let has_none = parts.is_empty();
        let parts = parts
            .into_iter()
            .map(|(series, part)| self.render_series(series, part, are_several, theme));
        let parts: Vec<_> = parts.collect();
        let cores = self.chosen == Tile::Cpu && !system.core_percent.is_empty();
        self.render_body("part", label, theme, cx)
            .when(has_none, |body| body.child(text::NO_NUMBERS))
            .children(parts)
            .when(cores, |body| body.child(self.render_cores(theme)))
    }

    fn render_series(
        &self,
        series: Series,
        part: Part,
        is_one_of_several: bool,
        theme: Theme,
    ) -> impl IntoElement + use<> {
        let Part {
            name,
            kind,
            axis,
            top,
            facts: numbers,
        } = part;
        let color = theme.series(series);
        let height = if is_one_of_several {
            CHART_HEIGHTS.1
        } else {
            CHART_HEIGHTS.0
        };
        let line = chart(
            self.history.points(series, self.taken),
            self.top_of(series),
            color,
            Some(theme.grid),
        );
        let legend = |left: &'static str, right: String| {
            div()
                .flex()
                .justify_between()
                .child(small(left, theme))
                .child(small(right, theme))
        };
        div()
            .debug_selector(|| format!("part-{series:?}"))
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .when(is_one_of_several, |part| {
                part.child(div().font_weight(FontWeight::SEMIBOLD).child(name))
            })
            .when(!kind.is_empty(), |part| part.child(small(kind, theme)))
            .child(legend(axis, top))
            .child(
                div()
                    .debug_selector(|| "chart".into())
                    .h(px(height))
                    .bg(theme.chart)
                    .border_1()
                    .border_color(color)
                    .child(line),
            )
            .child(legend(text::MINUTE_AGO, text::NOW.into()))
            .child(div().pt_1().child(facts(numbers, theme)))
    }

    fn render_cores(&self, theme: Theme) -> impl IntoElement + use<> {
        let percents = &self.table.system().core_percent;
        let spoken = percents.iter().map(|percent| format!("{percent:.0}%"));
        let label = format!(
            "{}: {}",
            text::EACH_PROCESSOR,
            spoken.collect::<Vec<_>>().join(", ")
        );
        let cores = percents.iter().map(|percent| {
            div()
                .relative()
                .h(px(32.0))
                .overflow_hidden()
                .rounded(px(3.0))
                .bg(theme.chart)
                .border_1()
                .border_color(theme.border)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(relative(percent / 100.0))
                        .bg(theme.core),
                )
                .child(div().relative().child(format!("{percent:.0}%")))
        });
        div()
            .id("cores")
            .debug_selector(|| "cores".into())
            .role(Role::Group)
            .aria_label(label)
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(small(text::EACH_PROCESSOR, theme))
            .child(
                div()
                    .grid()
                    .grid_cols(CORES_IN_A_ROW)
                    .gap_1()
                    .children(cores),
            )
    }
}
