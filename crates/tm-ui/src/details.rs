//! In the panel: more about the selected line, and what can be done with it.

use gpui::{
    AnyElement, ClickEvent, Context, Div, IntoElement, Stateful, Task, div, prelude::*, px,
};
use tm_collector::{Details, DetailsError};
use tm_core::{Column, ProcessKey};

use crate::actions::Verb;
use crate::app::TaskManager;
use crate::control::{Glyph, button, glyph, main_button};
use crate::format::{NOTHING, shown_text};
use crate::panel::{facts, small};
use crate::table::{Cells, Selection};
use crate::text;
use crate::theme::Theme;

/// Windows allows 32,767 characters, which nobody reads here.
const LIMIT: usize = 4096;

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

    /// What can be done with the selected line, and more about it.
    pub(crate) fn render_selected(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let selection = self.table.selection()?;
        let Cells {
            name,
            pid,
            cpu,
            working_set,
            private_bytes,
            io,
        } = self.table.cells(self.table.selected_line()?)?;
        let last = match &selection {
            Selection::Process { .. } => (text::column(Column::Pid), pid),
            Selection::App { processes, .. } => (text::PROCESSES, processes.to_string()),
        };
        let numbers = vec![
            (text::column(Column::Cpu), cpu),
            (text::column(Column::WorkingSet), working_set),
            (text::column(Column::PrivateBytes), private_bytes),
            (text::column(Column::Io), io),
            last,
        ];
        let (Selection::Process { path, .. } | Selection::App { path, .. }) = &selection;
        let has_path = path.is_some();
        let path = match path {
            Some(path) => shown_text(path, LIMIT),
            None => NOTHING.into(),
        };
        let mut lines = vec![(text::PATH, path)];
        let is_process = matches!(selection, Selection::Process { .. });
        if is_process {
            let answer = self.answer.as_ref();
            let command_line = answer.and_then(|answer| answer.command_line.clone());
            let command_line = command_line.unwrap_or_else(|| text::READING.into());
            lines.push((text::COMMAND_LINE, command_line));
            if answer.is_some_and(|answer| answer.is_32_bit) {
                lines.push((text::KIND, text::IS_32_BIT.into()));
            }
        }
        // Without the numbers: a screen reader would say them again with every snapshot.
        let spoken = lines.iter().map(|(name, value)| format!("{name} {value}"));
        let label = format!("{name}: {}", spoken.collect::<Vec<_>>().join(", "));
        let body = self
            .render_body("details", label, theme, cx)
            .child(self.render_actions(is_process, has_path, theme, cx))
            .child(facts(numbers, theme))
            .children(lines.into_iter().map(|(name, value)| {
                div()
                    .flex_none()
                    .child(small(name, theme))
                    .child(div().child(value))
            }));
        Some(body.into_any_element())
    }

    /// The buttons for the selected line. They stay in place, whatever is selected.
    fn render_actions(
        &self,
        is_process: bool,
        has_path: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = |button: Stateful<Div>| {
            button
                .h(px(34.0))
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .whitespace_nowrap()
        };
        let act = |id: &'static str, verb: Verb| {
            let name = text::verb(verb);
            let button = if verb == Verb::Close {
                main_button(id, name, theme)
            } else {
                button(id, name, theme).bg(theme.control)
            };
            look(button)
                .debug_selector(|| id.into())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if verb != Verb::Locate || has_path {
                        this.act_on_selected(verb, window, cx);
                    }
                }))
                .child(name)
        };
        let priority = look(button("priority", text::PRIORITY, theme).bg(theme.control))
            .debug_selector(|| "priority".into())
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                this.open_priorities(event.position(), window, cx);
            }))
            .child(text::PRIORITY)
            .child(glyph(Glyph::ChevronDown, 10.0));
        let locate = act("locate", Verb::Locate).when(!has_path, |button| {
            button
                .aria_description(text::NO_PATH)
                .text_color(theme.muted)
                .opacity(0.5)
                .cursor_default()
        });
        div()
            .flex_none()
            .grid()
            .grid_cols(2)
            .gap_2()
            .child(act("close", Verb::Close))
            .child(act("end", Verb::End))
            .when(self.control.can_suspend(), |buttons| {
                buttons
                    .child(act("suspend", Verb::Suspend))
                    .child(act("resume", Verb::Resume))
            })
            // An app has no root of its own.
            .when(is_process, |buttons| {
                buttons.child(act("end-tree", Verb::EndTree))
            })
            .child(priority)
            .child(locate)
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
