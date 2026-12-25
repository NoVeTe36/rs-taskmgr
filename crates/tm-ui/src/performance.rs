//! The page about the whole machine: a card for each part, and one of them in large.

use gpui::{
    AccessibleAction, AnyElement, Context, FontWeight, IntoElement, MouseButton, MouseDownEvent,
    Pixels, Role, Window, div, point, prelude::*, px, relative,
};
use tm_core::Series;

use crate::app::{Rhythm, TaskManager};
use crate::chart::chart;
use crate::control::{choice, mark, option, title_row};
use crate::list::{Down, First, Last, PageDown, PageUp, Up};
use crate::machine::{self, Card, Part};
use crate::text;
use crate::theme::Theme;

const CARDS_WIDTH: f32 = 236.0;
/// At both sides of the large chart.
const PADDING: f32 = 20.0;
/// Of the window, so that the numbers below still fit.
const CHART_SHARE: f32 = 0.38;
const CHART_HEIGHTS: (f32, f32) = (150.0, 460.0);
/// Machines with more processors than [`FEW_CORES`] have up to twice as many in a row, if each
/// number has room.
const CORES_IN_A_ROW: u16 = 8;
const FEW_CORES: usize = 32;
/// For `100%`, the border and the gap.
const CORE_WIDTH: f32 = 42.0;
/// How far an arrow key scrolls.
const STEP: Pixels = px(48.0);

impl TaskManager {
    /// The chosen part, or the processors if that part is gone.
    pub(crate) fn chosen_part(&self, cards: &[Card]) -> usize {
        let chosen = cards.iter().position(|card| card.series == self.chosen);
        chosen.unwrap_or(0)
    }

    pub(crate) fn render_performance(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let cards = machine::cards(self.table.system());
        let chosen = self.chosen_part(&cards);
        let series = cards.get(chosen).map_or(Series::Cpu, |card| card.series);
        let part = machine::part(
            series,
            self.table.system(),
            &self.history,
            self.taken,
            self.table.rows().len(),
        );
        let rhythms = [Rhythm::Second, Rhythm::TwoSeconds, Rhythm::Paused].map(|rhythm| {
            option(rhythm.name(), self.rhythm == rhythm, theme)
                .debug_selector(|| format!("rhythm-{rhythm:?}"))
                .on_click(cx.listener(move |this, _, _, cx| this.set_rhythm(rhythm, cx)))
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                title_row(text::PERFORMANCE, theme)
                    .child(div().text_color(theme.muted).child(text::RHYTHM))
                    .child(choice(rhythms, theme)),
            )
            .children(self.render_warning(theme))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.render_cards(cards, chosen, theme, cx))
                    .children(part.map(|part| self.render_part(series, part, theme, window, cx))),
            )
    }

    fn render_cards(
        &self,
        cards: Vec<Card>,
        chosen: usize,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let count = cards.len();
        let cards: Vec<_> = cards
            .into_iter()
            .enumerate()
            .map(|(position, card)| {
                self.render_card(position, count, card, position == chosen, theme, cx)
            })
            .collect();
        div()
            .id("cards")
            .debug_selector(|| "cards".into())
            .role(Role::List)
            .aria_label(text::PERFORMANCE)
            .key_context("List")
            .track_focus(&self.cards_focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| {
                this.go_to_part(|chosen| chosen.saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|this, _: &Down, _, cx| {
                this.go_to_part(|chosen| chosen + 1, cx);
            }))
            .on_action(cx.listener(|this, _: &First, _, cx| this.go_to_part(|_| 0, cx)))
            .on_action(cx.listener(|this, _: &Last, _, cx| this.go_to_part(|_| usize::MAX, cx)))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(move |style| style.border_color(theme.accent))
            .overflow_y_scroll()
            .track_scroll(&self.cards_scroll)
            .flex_none()
            .w(px(CARDS_WIDTH))
            .p(px(6.0))
            .flex()
            .flex_col()
            .gap_1()
            .children(cards)
    }

    fn render_card(
        &self,
        position: usize,
        count: usize,
        card: Card,
        is_chosen: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Card {
            series,
            name,
            lines,
        } = card;
        let color = theme.series(series);
        let line = chart(
            self.history.points(series, self.taken),
            self.top_of(series),
            color,
            None,
        );
        div()
            .id(position)
            .debug_selector(|| format!("card-{series:?}"))
            .role(Role::ListItem)
            .aria_label(text::line_label(&name, position + 1, count))
            .aria_description(lines.join(", "))
            .aria_position_in_set(position + 1)
            .aria_size_of_set(count)
            .aria_selected(is_chosen)
            .when(is_chosen, |card| {
                card.aria_active_descendant()
                    .bg(theme.selected)
                    .child(mark(theme))
            })
            .when(!is_chosen, |card| card.hover(|card| card.bg(theme.hover)))
            .on_a11y_action(AccessibleAction::Click, {
                let view = cx.weak_entity();
                move |_, window, cx| {
                    // Fails only when the view is gone.
                    let _ = view.update(cx, |this, cx| this.choose_part(series, window, cx));
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.choose_part(series, window, cx);
                }),
            )
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(64.0))
            .px_3()
            .py_1()
            .rounded(px(4.0))
            .child(
                div()
                    .debug_selector(|| format!("chart-{series:?}"))
                    .flex_none()
                    .w(px(72.0))
                    .h(px(46.0))
                    .bg(theme.chart)
                    .border_1()
                    .border_color(color)
                    .child(line),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(15.0)).truncate().child(name))
                    .children(lines.into_iter().map(|line| {
                        div()
                            .text_size(px(12.0))
                            .line_height(px(17.0))
                            .text_color(theme.muted)
                            .truncate()
                            .child(line)
                    })),
            )
            .into_any_element()
    }

    /// Percentages always have the same scale. The network has no end, so its peak is the scale.
    fn top_of(&self, series: Series) -> f32 {
        match series {
            Series::Network => self.history.largest(series, self.taken),
            Series::Cpu | Series::Memory | Series::Disk(_) | Series::Gpu(_) => 100.0,
        }
    }

    fn render_part(
        &self,
        series: Series,
        part: Part,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Part {
            name,
            kind,
            axis,
            top,
            facts,
        } = part;
        let color = theme.series(series);
        let line = chart(
            self.history.points(series, self.taken),
            self.top_of(series),
            color,
            Some(theme.grid),
        );
        let window_height: f32 = window.viewport_size().height.into();
        let height = (window_height * CHART_SHARE).clamp(CHART_HEIGHTS.0, CHART_HEIGHTS.1);
        let spoken = facts.iter().map(|(name, value)| format!("{name} {value}"));
        let label = format!("{name}: {}", spoken.collect::<Vec<_>>().join(", "));
        let legend = |left: &'static str, right: String| {
            div()
                .flex()
                .justify_between()
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(left)
                .child(right)
        };
        let cores = (series == Series::Cpu).then(|| self.render_cores(theme, window));
        div()
            .id("part")
            .debug_selector(|| "part".into())
            .role(Role::Group)
            .aria_label(label)
            .key_context("List")
            .track_focus(&self.part_focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| this.scroll_part(-STEP, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.scroll_part(STEP, cx)))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| {
                this.scroll_part(-this.part_scroll.bounds().size.height, cx);
            }))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                this.scroll_part(this.part_scroll.bounds().size.height, cx);
            }))
            .on_action(cx.listener(|this, _: &First, _, cx| {
                this.scroll_part(-this.part_scroll.max_offset().y, cx);
            }))
            .on_action(cx.listener(|this, _: &Last, _, cx| {
                this.scroll_part(this.part_scroll.max_offset().y, cx);
            }))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(move |style| style.border_color(theme.accent))
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.part_scroll)
            .flex()
            .flex_col()
            .gap_3()
            .px(px(PADDING))
            .py_3()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(28.0))
                            .line_height(px(36.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(div().min_w_0().truncate().text_size(px(15.0)).child(kind)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1()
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
                    .child(legend(text::MINUTE_AGO, text::NOW.into())),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .gap_x_8()
                    .gap_y_2()
                    .children(facts.into_iter().map(|(name, value)| {
                        // As wide as most values get, so that the next one rarely moves.
                        div()
                            .min_w(px(110.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted)
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(22.0))
                                    .line_height(px(30.0))
                                    .whitespace_nowrap()
                                    .child(value),
                            )
                    })),
            )
            .children(cores)
    }

    fn scroll_part(&mut self, by: Pixels, cx: &mut Context<Self>) {
        let most = self.part_scroll.max_offset().y;
        let down = (by - self.part_scroll.offset().y).clamp(px(0.0), most);
        self.part_scroll.set_offset(point(px(0.0), -down));
        cx.notify();
    }

    fn render_cores(&self, theme: Theme, window: &Window) -> impl IntoElement + use<> {
        let percents = &self.table.system().core_percent;
        let columns = if percents.len() > FEW_CORES {
            let taken = self.nav_width(window) + px(CARDS_WIDTH + 2.0 * PADDING);
            let room: f32 = (window.viewport_size().width - taken).into();
            ((room / CORE_WIDTH) as u16).clamp(CORES_IN_A_ROW, 2 * CORES_IN_A_ROW)
        } else {
            CORES_IN_A_ROW
        };
        let spoken = percents.iter().map(|percent| format!("{percent:.0}%"));
        let label = format!(
            "{}: {}",
            text::EACH_PROCESSOR,
            spoken.collect::<Vec<_>>().join(", ")
        );
        let cores = percents.iter().map(|percent| {
            div()
                .relative()
                .h(px(36.0))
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
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.muted)
                    .child(text::EACH_PROCESSOR),
            )
            .child(div().grid().grid_cols(columns).gap_1().children(cores))
    }

    fn choose_part(&mut self, series: Series, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.cards_focus, cx);
        self.chosen = series;
        cx.notify();
    }

    fn go_to_part(&mut self, place: impl FnOnce(usize) -> usize, cx: &mut Context<Self>) {
        let cards = machine::cards(self.table.system());
        let next = place(self.chosen_part(&cards)).min(cards.len().saturating_sub(1));
        if let Some(card) = cards.get(next) {
            self.chosen = card.series;
            self.cards_scroll.scroll_to_item(next);
            cx.notify();
        }
    }
}
