//! A small line of the last minute.

use gpui::{IntoElement, PathBuilder, Pixels, canvas, point, prelude::*, px};

use crate::theme::Theme;

const LINE: Pixels = px(1.5);

/// `points` is what [`History::points`](tm_core::History::points) gives, and `top` the value at
/// the upper edge.
pub fn chart(
    points: impl Iterator<Item = (f32, Option<f32>)>,
    top: f32,
    theme: Theme,
) -> impl IntoElement {
    let lines = lines(points, top);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            // Half of the line would be outside at the edges.
            let (width, height) = (bounds.size.width, bounds.size.height - LINE);
            let place = |(x, y): (f32, f32)| {
                bounds.origin + point(width * x, LINE / 2.0 + height * (1.0 - y))
            };
            for line in &lines {
                let mut path = PathBuilder::stroke(LINE);
                let mut points = line.iter().copied().map(place);
                let Some(first) = points.next() else {
                    continue;
                };
                path.move_to(first);
                // A value between two gaps still has to be seen.
                if line.len() == 1 {
                    path.line_to(first + point(LINE, px(0.0)));
                }
                for next in points {
                    path.line_to(next);
                }
                // Fails for a line without any extent, which nobody would see.
                if let Ok(path) = path.build() {
                    window.paint_path(path, theme.accent);
                }
            }
        },
    )
    .size_full()
}

/// The parts between the gaps, from 0 to 1 to the right and upwards.
fn lines(points: impl Iterator<Item = (f32, Option<f32>)>, top: f32) -> Vec<Vec<(f32, f32)>> {
    let mut lines = vec![Vec::new()];
    for (x, value) in points {
        match (value, lines.last_mut()) {
            (Some(value), Some(line)) => {
                let y = if top > 0.0 { value / top } else { 0.0 };
                line.push((x, y.clamp(0.0, 1.0)));
            }
            _ => lines.push(Vec::new()),
        }
    }
    lines.retain(|line| !line.is_empty());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_follows_the_largest_value() {
        let points = [(0.0, Some(0.0)), (0.5, Some(20.0)), (1.0, Some(40.0))];
        let line = vec![(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)];
        assert_eq!(lines(points.into_iter(), 40.0), [line]);
        // Nothing but zeros: along the lower edge.
        let zeros = [(0.0, Some(0.0)), (1.0, Some(0.0))];
        assert_eq!(lines(zeros.into_iter(), 0.0), [[(0.0, 0.0), (1.0, 0.0)]]);
    }

    #[test]
    fn a_gap_ends_the_line() {
        let points = [
            (0.0, None),
            (0.2, Some(1.0)),
            (0.4, None),
            (0.6, None),
            (0.8, Some(1.0)),
        ];
        assert_eq!(lines(points.into_iter(), 1.0), [[(0.2, 1.0)], [(0.8, 1.0)]]);
    }
}
