use gpui::{Div, ElementId, FontWeight, Role, SharedString, Stateful, div, prelude::*, px};

use crate::text;
use crate::theme::Theme;

/// Pictures from the font that Windows 11 uses for its own buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Menu = 0xe700,
    ChevronDown = 0xe70d,
    Cancel = 0xe711,
    Settings = 0xe713,
    Search = 0xe721,
    ChevronRight = 0xe76c,
    Power = 0xe7e8,
    FolderOpen = 0xe838,
    Admin = 0xe7ef,
    ViewAll = 0xe8a9,
    Diagnostic = 0xe9d9,
}

/// Says nothing to a screen reader: what it belongs to has a name.
pub fn glyph(glyph: Glyph, size: f32) -> Div {
    let character = char::from_u32(glyph as u32).unwrap_or(' ');
    div()
        .flex_none()
        .font_family("Segoe Fluent Icons")
        .text_size(px(size))
        .line_height(px(size))
        .child(character.to_string())
}

/// Something to press, with the mouse, or with Enter once Tab has reached it.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: Theme,
) -> Stateful<Div> {
    bare_button(id, label, theme).hover(move |style| style.bg(theme.hover))
}

/// The button that answers yes, in the colour of Windows.
pub fn main_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: Theme,
) -> Stateful<Div> {
    bare_button(id, label, theme)
        .bg(theme.accent)
        .text_color(theme.on_accent)
        // The colour of the others would not be seen around this one.
        .focus_visible(move |style| style.border_color(theme.text))
        .hover(|style| style.opacity(0.9))
}

fn bare_button(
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
        .rounded(px(4.0))
        .cursor_pointer()
}

/// A button with a picture before its name.
pub fn command(
    id: &'static str,
    picture: Glyph,
    name: impl Into<SharedString>,
    theme: Theme,
) -> Stateful<Div> {
    let name = name.into();
    button(id, name.clone(), theme)
        .debug_selector(|| id.into())
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .h(px(32.0))
        .px_3()
        .whitespace_nowrap()
        .child(glyph(picture, 14.0))
        .child(name)
}

/// A line below a list, about what the user did last.
pub fn message_strip(
    id: &'static str,
    message: String,
    is_problem: bool,
    theme: Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(|| id.into())
        .role(Role::Status)
        .aria_label(message.clone())
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .pl_5()
        .pr_3()
        .py_1()
        .bg(if is_problem {
            theme.warning
        } else {
            theme.panel
        })
        .border_t_1()
        .border_color(theme.border)
        .child(div().flex_1().min_w_0().child(message))
}

/// Takes a [`message_strip`] away.
pub fn dismiss_button(id: &'static str, theme: Theme) -> Stateful<Div> {
    button(id, text::DISMISS, theme)
        .debug_selector(|| id.into())
        .flex_none()
        .px_2()
        .child("✕")
}

/// In a [`message_strip`] about something that needs administrator rights.
pub fn elevate_button(id: &'static str, theme: Theme) -> Stateful<Div> {
    button(id, text::RESTART_ELEVATED, theme)
        .debug_selector(|| id.into())
        .flex_none()
        .px_3()
        .border_color(theme.border)
        .child(format!("🛡 {}", text::RESTART_ELEVATED))
}

/// One of the buttons in a [`choice`].
pub fn option(name: &'static str, is_chosen: bool, theme: Theme) -> Stateful<Div> {
    button(name, name, theme)
        .aria_toggled(is_chosen.into())
        .px_3()
        .py(px(3.0))
        .whitespace_nowrap()
        .when(is_chosen, |button| button.bg(theme.chosen))
        .when(!is_chosen, |button| button.text_color(theme.muted))
        .child(name)
}

/// Buttons side by side, of which one is pressed.
pub fn choice(options: impl IntoIterator<Item = impl IntoElement>, theme: Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .gap(px(2.0))
        .p(px(2.0))
        .rounded(px(6.0))
        .bg(theme.control)
        .children(options)
}

/// The top of a page. What is added to it stands at the right, or below in a narrow window.
pub fn title_row(title: &'static str, theme: Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_2()
        .min_h(px(60.0))
        .pl_5()
        .pr_3()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .id("title")
                .role(Role::Heading)
                .aria_label(title)
                .text_size(px(20.0))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(title),
        )
        .child(div().flex_1())
}

/// The mark at the left of what is chosen in a column.
pub fn mark(theme: Theme) -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .my_auto()
        .w(px(3.0))
        .h(px(16.0))
        .rounded(px(2.0))
        .bg(theme.accent)
}
