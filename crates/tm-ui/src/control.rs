use gpui::{Div, ElementId, Role, SharedString, Stateful, div, prelude::*, px};

use crate::theme::Theme;

/// Something to press, with the mouse, or with Enter once Tab has reached it.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(move |style| style.border_color(theme.accent))
        .hover(move |style| style.bg(theme.hover))
        .rounded(px(4.0))
        .cursor_pointer()
}
