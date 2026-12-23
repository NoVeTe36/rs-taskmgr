use gpui::{IntoElement, Role, div, prelude::*, px, relative};
use tm_core::SystemRow;

use crate::format::Overview;
use crate::text;
use crate::theme::Theme;

/// Enough for `100,0%`, `1023,99 GB / 1024,00 GB` and `1023 MB/s`.
const PERCENT_WIDTH: f32 = 48.0;
const MEMORY_WIDTH: f32 = 170.0;
const RATE_WIDTH: f32 = 76.0;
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
    // Fixed widths: if the strip wrapped because a number grew, the table would move under the
    // pointer.
    let part = |name: &'static str, values: Vec<(&'static str, String, f32)>| {
        let spoken: Vec<_> = values
            .iter()
            .map(|(what, value, _)| format!("{what} {value}"))
            .collect();
        div()
            .id(name)
            .role(Role::Label)
            .aria_label(format!("{name} {}", spoken.join(", ")))
            .flex()
            .flex_none()
            .gap_2()
            .child(div().text_color(theme.muted).child(name))
            .children(values.into_iter().map(|(what, value, width)| {
                div()
                    .flex()
                    .gap_1()
                    .whitespace_nowrap()
                    .child(what)
                    .child(div().w(px(width)).flex_none().child(value))
            }))
    };
    div()
        .id("overview")
        .debug_selector(|| "overview".into())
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
                .child(part(text::CPU, vec![("", cpu, PERCENT_WIDTH)]))
                .child(render_cores(&system.core_percent, theme)),
        )
        .child(part(text::MEMORY, vec![("", memory, MEMORY_WIDTH)]))
        .child(part(
            text::DISK,
            vec![
                (text::READ, disk_read, RATE_WIDTH),
                (text::WRITTEN, disk_write, RATE_WIDTH),
            ],
        ))
        .child(part(
            text::NETWORK,
            vec![("↓", received, RATE_WIDTH), ("↑", sent, RATE_WIDTH)],
        ))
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
