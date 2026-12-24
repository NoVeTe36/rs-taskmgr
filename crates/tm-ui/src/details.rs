//! The strip below the table: more about the selected line.

use std::ffi::OsStr;

use gpui::{Context, IntoElement, Role, Task, div, prelude::*, px};
use tm_collector::{Details, DetailsError};
use tm_core::ProcessKey;

use crate::app::TaskManager;
use crate::format::{NOTHING, shown_text};
use crate::table::Selection;
use crate::text;
use crate::theme::Theme;

/// Windows allows 32,767 characters, which nobody reads here.
const LIMIT: usize = 4096;
/// Three lines of text, always, so that the table does not move when a line is selected.
const HEIGHT: f32 = 76.0;

/// What was read about one process, ready to be shown.
pub struct Answer {
    /// `None` while reading.
    pub command_line: Option<String>,
    pub is_32_bit: bool,
    about: ProcessKey,
    /// Dropped with the answer, so a late result never reaches the details of another process.
    _reading: Task<()>,
}

impl TaskManager {
    /// Reads the details of the selected process, unless they are here or on their way.
    pub(crate) fn read_details(&mut self, cx: &mut Context<Self>) {
        let Some(Selection::Process { key, .. }) = self.table.selection() else {
            self.answer = None;
            return;
        };
        if self
            .answer
            .as_ref()
            .is_some_and(|answer| answer.about == key)
        {
            return;
        }
        let source = self.details.clone();
        let read = cx.background_spawn(async move { shown(source.details(key)) });
        let reading = cx.spawn(async move |this, cx| {
            let (command_line, is_32_bit) = read.await;
            // Fails only when the view is gone.
            let _ = this.update(cx, |this, cx| {
                if let Some(answer) = &mut this.answer {
                    answer.command_line = Some(command_line);
                    answer.is_32_bit = is_32_bit;
                    cx.notify();
                }
            });
        });
        self.answer = Some(Answer {
            command_line: None,
            is_32_bit: false,
            about: key,
            _reading: reading,
        });
    }

    pub(crate) fn render_details(&self, theme: Theme) -> impl IntoElement + use<> {
        let shown_path = |path: Option<&OsStr>| match path {
            Some(path) => shown_text(path, LIMIT),
            None => NOTHING.into(),
        };
        let lines: Vec<(&str, String)> = match self.table.selection() {
            None => vec![("", text::NOTHING_SELECTED.into())],
            Some(Selection::App { path, processes }) => vec![
                (text::PATH, shown_path(path.as_deref())),
                ("", text::processes(processes)),
            ],
            Some(Selection::Process { path, .. }) => {
                let answer = self.answer.as_ref();
                let command_line = answer.and_then(|answer| answer.command_line.clone());
                let mut lines = vec![
                    (text::PATH, shown_path(path.as_deref())),
                    (
                        text::COMMAND_LINE,
                        command_line.unwrap_or_else(|| text::READING.into()),
                    ),
                ];
                if answer.is_some_and(|answer| answer.is_32_bit) {
                    lines.insert(0, ("", text::IS_32_BIT.into()));
                }
                lines
            }
        };
        let label = lines
            .iter()
            .map(|(name, value)| format!("{name} {value}").trim_start().to_owned())
            .collect::<Vec<_>>()
            .join(", ");
        div()
            .id("details")
            .debug_selector(|| "details".into())
            .role(Role::Group)
            .aria_label(label)
            .flex_none()
            .h(px(HEIGHT))
            .overflow_y_scroll()
            .px_5()
            .py_1()
            .bg(theme.panel)
            .border_t_1()
            .border_color(theme.border)
            .children(lines.into_iter().map(|(name, value)| {
                div()
                    .flex()
                    .gap_2()
                    .when(!name.is_empty(), |line| {
                        line.child(div().flex_none().text_color(theme.muted).child(name))
                    })
                    .child(div().flex_1().min_w_0().child(value))
            }))
    }
}

/// The command line, or why there is none, and whether the process is a 32-bit one.
fn shown(details: Result<Details, DetailsError>) -> (String, bool) {
    match details {
        Ok(details) if details.command_line.is_empty() => (NOTHING.into(), details.is_32_bit),
        Ok(details) => (shown_text(&details.command_line, LIMIT), details.is_32_bit),
        Err(error) => (text::no_details(&error), false),
    }
}
