use gpui::{IntoElement, Role, div, prelude::*, px, relative};
use tm_core::SystemRow;

use crate::format::Overview;
use crate::text;
use crate::theme::Theme;

const CORE_WIDTH: f32 = 6.0;
const CORE_GAP: f32 = 2.0;
/// Processors after this many continue in a second row.
const CORES_IN_A_ROW: usize = 32;

pub fn render(system: &SystemRow, theme: Theme) -> impl IntoElement + use<> {
    let Overview {
        cpu,
        memory,
        disk_read,
        disk_write,
        received,
        sent,
    } = Overview::of(system);
    let part = |name: &'static str, value: String| {
        div()
            .id(name)
            .role(Role::Label)
            .aria_label(format!("{name} {value}"))
            .flex()
            .flex_none()
            .gap_2()
            .child(div().text_color(theme.muted).child(name))
            .child(value)
    };
    div()
        .id("overview")
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_x_6()
        .px_3()
        .py_2()
        .bg(theme.panel)
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                // Wide enough for 100%, so that the bars stay where they are.
                .child(part(text::CPU, cpu).min_w(px(84.0)))
                .child(render_cores(&system.core_percent, theme)),
        )
        .child(part(text::MEMORY, memory))
        .child(part(text::DISK, format!("↑ {disk_read}  ↓ {disk_write}")))
        .child(part(text::NETWORK, format!("↓ {received}  ↑ {sent}")))
}

fn render_cores(percents: &[f32], theme: Theme) -> impl IntoElement + use<> {
    let columns = percents.len().min(CORES_IN_A_ROW) as f32;
    let bars = percents.iter().map(|percent| {
        div()
            .w(px(CORE_WIDTH))
            .h(px(20.0))
            .flex()
            .items_end()
            .bg(theme.border)
            .child(div().w_full().h(relative(percent / 100.0)).bg(theme.accent))
    });
    div()
        .flex()
        .flex_wrap()
        .gap(px(CORE_GAP))
        .w(px(columns * (CORE_WIDTH + CORE_GAP)))
        .children(bars)
}
