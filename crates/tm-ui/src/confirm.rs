//! The question before an action that can cost the user something.

use gpui::{
    AnyElement, ClickEvent, Context, Div, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent,
    Role, Stateful, Window, div, prelude::*, px, rgba,
};

use crate::actions::State;
use crate::app::{Escape, GoToFilter, NextControl, PreviousControl, TaskManager};
use crate::control::{button, main_button};
use crate::text;
use crate::theme::Theme;

/// The two answers.
pub struct Question {
    pub yes: FocusHandle,
    pub no: FocusHandle,
}

impl Question {
    pub fn new(cx: &mut Context<TaskManager>) -> Self {
        let answer = || cx.focus_handle().tab_index(0).tab_stop(true);
        Self {
            yes: answer(),
            no: answer(),
        }
    }

    fn other(&self, window: &mut Window, cx: &mut Context<TaskManager>) {
        let other = if self.yes.is_focused(window) {
            &self.no
        } else {
            &self.yes
        };
        window.focus(other, cx);
    }
}

impl TaskManager {
    /// Covers the window, and keeps mouse and keyboard from everything below.
    pub(crate) fn render_question(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let action = self.action.as_ref()?;
        if action.state != State::Asking {
            return None;
        }
        let (question, cost) = text::question(action);
        let is_risky = action.services > 0;
        let verb = text::verb(action.verb);
        let answer = |button: Stateful<Div>, name: &'static str, focus: &FocusHandle| {
            button.track_focus(focus).px_4().py_1().child(name)
        };
        // The coloured button is the one that Enter presses.
        let (yes, no) = if is_risky {
            let yes = button("yes", verb, theme).border_color(theme.border);
            (yes, main_button("no", text::CANCEL, theme))
        } else {
            let no = button("no", text::CANCEL, theme).border_color(theme.border);
            (main_button("yes", verb, theme), no)
        };
        let yes = yes.debug_selector(|| "yes".into());
        let no = no.debug_selector(|| "no".into());
        let panel = div()
            .id("question")
            .debug_selector(|| "question".into())
            .role(Role::AlertDialog)
            .aria_label(format!("{question} {cost}"))
            .w(px(440.0))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(8.0))
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            // A press beside the buttons is not a press beside the question.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().text_size(px(16.0)).child(question))
            .child(cost)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(answer(yes, verb, &self.question.yes).on_click(cx.listener(
                        |this, event: &ClickEvent, window, cx| {
                            // The second half of a double click on what asked this.
                            if event.click_count() < 2 {
                                this.confirm(window, cx);
                            }
                        },
                    )))
                    .child(
                        answer(no, text::CANCEL, &self.question.no)
                            .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
                    ),
            );
        let cover = div()
            .id("cover")
            .key_context("Question")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            // The key that led here may still be down, and must not answer the question.
            .capture_key_down(|event: &KeyDownEvent, _, cx| {
                if event.is_held {
                    cx.stop_propagation();
                }
            })
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &NextControl, window, cx| {
                this.question.other(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousControl, window, cx| {
                this.question.other(window, cx);
            }))
            .on_action(|_: &GoToFilter, _, _| {})
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| this.dismiss(window, cx)),
            )
            .child(panel);
        Some(cover.into_any_element())
    }
}
