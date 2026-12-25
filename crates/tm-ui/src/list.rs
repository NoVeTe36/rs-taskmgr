use gpui::{
    AccessibleAction, AnyElement, App, Context, DispatchPhase, KeyBinding, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, Role, ScrollStrategy, Window, actions, canvas,
    div, img, point, prelude::*, px, uniform_list,
};
use tm_core::Column;

use crate::actions::Verb;
use crate::app::TaskManager;
use crate::control::{Glyph, button, glyph, mark};
use crate::format;
use crate::machine;
use crate::scrollbar::{Thumb, thumb};
use crate::table::{Cells, Item, Line, Step};
use crate::text;
use crate::theme::Theme;

pub const ROW_HEIGHT: Pixels = px(32.0);
const HEADER_HEIGHT: Pixels = px(52.0);
const INDENT: f32 = 16.0;
pub const ICON_SIZE: Pixels = px(16.0);
/// Deeper lines are not indented further, so that their names stay in the column.
const DEEPEST_INDENT: u16 = 12;
const SCROLLBAR_WIDTH: Pixels = px(12.0);

actions!(
    list,
    [
        Up, Down, PageUp, PageDown, First, Last, Out, In, Close, End, OpenMenu
    ]
);

pub fn bind_keys(cx: &mut App) {
    let context = Some("List");
    cx.bind_keys([
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("pageup", PageUp, context),
        KeyBinding::new("pagedown", PageDown, context),
        KeyBinding::new("home", First, context),
        KeyBinding::new("end", Last, context),
        KeyBinding::new("left", Out, context),
        KeyBinding::new("right", In, context),
        KeyBinding::new("delete", Close, context),
        KeyBinding::new("shift-delete", End, context),
        KeyBinding::new("menu", OpenMenu, context),
        KeyBinding::new("shift-f10", OpenMenu, context),
    ]);
}

/// The thumb of the scroll bar while the mouse holds it.
#[derive(Clone, Copy, Debug)]
pub struct Grab {
    pressed_at: Pixels,
    /// How far the list was scrolled down then.
    offset: Pixels,
    ratio: f32,
}

impl TaskManager {
    pub(crate) fn render_list(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = uniform_list(
            "rows",
            self.table.lines().len(),
            cx.processor(move |this, lines: std::ops::Range<usize>, _, cx| {
                lines
                    .filter_map(|line| this.render_line(line, theme, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();

        let step = |step: Step| {
            move |this: &mut Self, cx: &mut Context<Self>| {
                this.step(step, cx);
            }
        };
        let (up, down) = (step(Step::Up), step(Step::Down));
        let (first, last) = (step(Step::First), step(Step::Last));
        let (out, r#in) = (step(Step::Out), step(Step::In));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.render_header(theme, cx))
            .child(
                div()
                    .id("list")
                    .role(Role::List)
                    .aria_label(text::PROCESSES)
                    .key_context("List")
                    .track_focus(&self.list_focus)
                    .on_action(cx.listener(move |this, _: &Up, _, cx| up(this, cx)))
                    .on_action(cx.listener(move |this, _: &Down, _, cx| down(this, cx)))
                    .on_action(cx.listener(move |this, _: &First, _, cx| first(this, cx)))
                    .on_action(cx.listener(move |this, _: &Last, _, cx| last(this, cx)))
                    .on_action(cx.listener(move |this, _: &Out, _, cx| out(this, cx)))
                    .on_action(cx.listener(move |this, _: &In, _, cx| r#in(this, cx)))
                    .on_action(cx.listener(|this, _: &PageUp, _, cx| {
                        this.step(Step::PageUp(this.page()), cx);
                    }))
                    .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                        this.step(Step::PageDown(this.page()), cx);
                    }))
                    .on_action(cx.listener(|this, _: &Close, window, cx| {
                        this.act_on_selected(Verb::Close, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &End, window, cx| {
                        this.act_on_selected(Verb::End, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &OpenMenu, window, cx| {
                        if let Some(position) = this.selected_position() {
                            this.open_menu(position, window, cx);
                        }
                    }))
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .when(self.table.lines().is_empty(), |list| {
                        list.child(
                            div()
                                .debug_selector(|| "no-match".into())
                                .p_4()
                                .child(text::NO_MATCH),
                        )
                    })
                    .child(rows)
                    .children(self.thumb().map(|thumb| render_thumb(thumb, theme, cx)))
                    .when(self.grab.is_some(), |list| list.child(follow_mouse(cx))),
            )
    }

    fn render_header(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let sort = self.table.sort();
        let (cpu, memory) = machine::totals(self.table.system());
        let io = format::rate(self.table.io_per_sec());
        let title = |column: Column| {
            // Of the whole machine, above the column that it is the sum of.
            let total = match column {
                Column::Name | Column::Pid | Column::PrivateBytes => "",
                Column::Cpu => &cpu,
                Column::WorkingSet => &memory,
                Column::Io => &io,
            };
            let name = text::column(column);
            let arrow = match (sort.column == column, sort.descending) {
                (false, _) => "",
                (true, true) => " ▼",
                (true, false) => " ▲",
            };
            let button = button(
                name,
                format!("{name}{arrow} {total}").trim_end().to_owned(),
                theme,
            )
            .debug_selector(|| format!("header-{column:?}"))
            .size_full()
            .flex()
            .flex_col()
            .justify_end()
            .px_2()
            .pb_1()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.table.sort_by(column);
                cx.notify();
            }));
            button
                .when(column != Column::Name, gpui::Styled::items_end)
                .when(column == Column::Name, gpui::Styled::pl_5)
                .whitespace_nowrap()
                .child(
                    div()
                        .text_size(px(17.0))
                        .line_height(px(22.0))
                        .text_color(theme.text)
                        .child(total.to_owned()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .child(format!("{name}{arrow}")),
                )
        };
        columns(
            title(Column::Name),
            [
                title(Column::Pid),
                title(Column::Cpu),
                title(Column::WorkingSet),
                title(Column::PrivateBytes),
                title(Column::Io),
            ],
        )
        .flex_none()
        .h(HEADER_HEIGHT)
        .border_b_1()
        .border_color(theme.border)
        .text_color(theme.muted)
    }

    fn render_line(
        &mut self,
        position: usize,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let line = *self.table.lines().get(position)?;
        let item = self.table.item(position)?;
        let Cells {
            name,
            pid,
            cpu,
            working_set,
            private_bytes,
            io,
        } = self.table.cells(position)?;
        let count = self.table.lines().len();
        let selected = self.table.selected_line() == Some(position);
        let [cpu_heat, set_heat, private_heat, io_heat] = self.table.heat(position)?;
        let numbers = [
            (Column::Pid, pid),
            (Column::Cpu, cpu),
            (Column::WorkingSet, working_set),
            (Column::PrivateBytes, private_bytes),
            (Column::Io, io),
        ];
        let description = numbers
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(column, value)| format!("{} {value}", text::column(*column)))
            .collect::<Vec<_>>()
            .join(", ");
        let label = text::line_label(&name, position + 1, count);
        let heats = [0, cpu_heat, set_heat, private_heat, io_heat];
        let mut heats = heats.into_iter();
        let cells = numbers.map(|(_, value)| {
            let heat = heats.next().and_then(|heat| theme.heat.get(heat).copied());
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_end()
                .px_2()
                .whitespace_nowrap()
                .when_some(heat, gpui::Styled::bg)
                .child(value)
        });

        let arrow = self.render_arrow(position, line, &item, theme, cx);
        let program = self.table.program(position);
        let icon = program.and_then(|(app, path)| self.icons.borrow_mut().get(app, path));
        // Takes its place before it is there, so that the names stay in line.
        let icon = div()
            .debug_selector(|| format!("icon-{position}"))
            .size(ICON_SIZE)
            .mr(px(6.0))
            .flex_none()
            .children(icon.map(|icon| img(icon).size_full()));
        let depth = f32::from(line.depth().min(DEEPEST_INDENT));
        let name = div()
            .flex()
            .items_center()
            .size_full()
            .overflow_hidden()
            .pl(px(8.0 + INDENT * depth))
            .child(arrow)
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(name));
        let row = columns(name, cells)
            .id(position)
            .debug_selector(|| format!("row-{position}"))
            .role(Role::ListItem)
            .aria_label(label)
            .aria_description(description)
            .aria_position_in_set(position + 1)
            .aria_size_of_set(count)
            .aria_selected(selected)
            .when(selected, |row| row.aria_active_descendant())
            .h(ROW_HEIGHT)
            .relative()
            .when(selected, |row| row.bg(theme.selected).child(mark(theme)))
            .when(!selected, |row| row.hover(|row| row.bg(theme.hover)))
            .on_a11y_action(AccessibleAction::Click, {
                let (view, item) = (cx.weak_entity(), item.clone());
                move |_, window, cx| {
                    // Fails only when the view is gone.
                    let _ = view.update(cx, |this, cx| this.select(&item, window, cx));
                }
            })
            // On the press and not on the release: by then another process may be here.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let item = item.clone();
                    move |this, _: &MouseDownEvent, window, cx| this.select(&item, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.select(&item, window, cx);
                    this.open_menu(event.position, window, cx);
                    // The press would give the focus back to the list.
                    window.prevent_default();
                }),
            );
        Some(row.into_any_element())
    }

    /// The mark that opens and closes a line, or as much empty space.
    fn render_arrow(
        &self,
        position: usize,
        line: Line,
        item: &Item,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let space = div()
            .id(("arrow", position))
            .w(px(INDENT))
            .h_full()
            .flex()
            .items_center()
            .flex_none()
            .text_color(theme.muted);
        let Some(open) = line.open().filter(|_| self.table.can_fold()) else {
            return space;
        };
        let item = item.clone();
        space
            .debug_selector(|| format!("arrow-{position}"))
            .role(Role::Button)
            .aria_label(if open { text::CLOSE } else { text::OPEN })
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.list_focus, cx);
                    this.table.set_open(&item, !open);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(glyph(
                if open {
                    Glyph::ChevronDown
                } else {
                    Glyph::ChevronRight
                },
                10.0,
            ))
    }

    fn select(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.list_focus, cx);
        self.table.select(Some(item.clone()));
        cx.notify();
    }

    pub(crate) fn act_on_selected(
        &mut self,
        verb: Verb,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(subject) = self.table.subject() {
            self.act(verb, &subject, window, cx);
        }
    }

    /// Below the start of the selected line, or as near as the list goes.
    fn selected_position(&self) -> Option<Point<Pixels>> {
        let line = self.table.selected_line()?;
        let handle = self.scroll.0.borrow().base_handle.clone();
        let (list, offset) = (handle.bounds(), handle.offset().y);
        let below = ROW_HEIGHT * (line + 1) as f32 + offset;
        let down = below.clamp(px(0.0), list.size.height);
        Some(list.origin + point(px(4.0 + INDENT), down))
    }

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        self.table.step(step);
        if let Some(line) = self.table.selected_line() {
            self.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn view_height(&self) -> Pixels {
        self.scroll.0.borrow().base_handle.bounds().size.height
    }

    /// How many lines a page key moves.
    fn page(&self) -> usize {
        ((self.view_height() / ROW_HEIGHT) as usize)
            .saturating_sub(1)
            .max(1)
    }

    fn thumb(&self) -> Option<Thumb> {
        let content = ROW_HEIGHT * self.table.lines().len() as f32;
        let offset = -self.scroll.0.borrow().base_handle.offset().y;
        thumb(self.view_height().into(), content.into(), offset.into())
    }

    fn grab(&mut self, thumb: Thumb, pressed_at: Pixels) {
        self.grab = Some(Grab {
            pressed_at,
            offset: -self.scroll.0.borrow().base_handle.offset().y,
            ratio: thumb.ratio,
        });
    }

    /// Moves the list along with the grabbed thumb.
    fn drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(grab) = self.grab else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.grab = None;
            return;
        }
        let content = ROW_HEIGHT * self.table.lines().len() as f32;
        let hidden = (content - self.view_height()).max(px(0.0));
        let offset = grab.offset + (event.position.y - grab.pressed_at) * grab.ratio;
        let handle = self.scroll.0.borrow().base_handle.clone();
        handle.set_offset(point(px(0.0), -offset.clamp(px(0.0), hidden)));
        cx.notify();
    }
}

fn render_thumb(thumb: Thumb, theme: Theme, cx: &mut Context<TaskManager>) -> impl IntoElement {
    div()
        .id("thumb")
        .debug_selector(|| "thumb".into())
        .absolute()
        .right_0()
        .top(px(thumb.top))
        .h(px(thumb.height))
        .w(SCROLLBAR_WIDTH)
        .p(px(3.0))
        // Keeps the press from the row behind.
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.grab(thumb, event.position.y);
                cx.notify();
            }),
        )
        .child(
            div()
                .size_full()
                .rounded(px(3.0))
                .bg(theme.muted)
                .opacity(0.6),
        )
}

/// Follows the mouse anywhere, also outside the list and the window.
fn follow_mouse(cx: &mut Context<TaskManager>) -> impl IntoElement {
    let view = cx.weak_entity();
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    // Fails only when the window is gone.
                    let _ = view.update(cx, |this, cx| this.drag(event, cx));
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// The same widths for the header and for each line.
fn columns<E: IntoElement>(name: impl IntoElement, numbers: [E; 5]) -> gpui::Div {
    let widths = [72.0, 76.0, 104.0, 104.0, 96.0].map(px);
    div()
        .w_full()
        .flex()
        .pr(SCROLLBAR_WIDTH)
        .child(div().flex_1().min_w_0().h_full().child(name))
        .children(
            numbers
                .into_iter()
                .zip(widths)
                .map(|(number, width)| div().w(width).h_full().flex_none().child(number)),
        )
}
