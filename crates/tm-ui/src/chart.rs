//! The last minute as a line, filled below.

use gpui::{
    Bounds, IntoElement, PathBuilder, Pixels, Rgba, Window, canvas, fill, point, prelude::*, px,
    size,
};

const LINE: Pixels = px(1.5);

/// How much of the colour is left below the line.
const FILL: f32 = 0.2;
const COLUMNS: u8 = 12;
const ROWS: u8 = 10;

/// `points` is what [`History::points`](tm_core::History::points) gives, and `top` the value at
/// the upper edge. Without `grid`, there are no lines behind it.
pub fn chart(
    points: impl Iterator<Item = (f32, Option<f32>)>,
    top: f32,
    color: Rgba,
    grid: Option<Rgba>,
) -> impl IntoElement {
    let lines = lines(points, top);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if let Some(color) = grid {
                paint_grid(bounds, color, window);
            }
            // Half of the line would be outside at the edges.
            let (width, height) = (bounds.size.width, bounds.size.height - LINE);
            let place = |(x, y): (f32, f32)| {
                bounds.origin + point(width * x, LINE / 2.0 + height * (1.0 - y))
            };
            for line in &lines {
                let (Some(&first), Some(&last)) = (line.first(), line.last()) else {
                    continue;
                };
                let mut path = PathBuilder::stroke(LINE);
                path.move_to(place(first));
                // A value between two gaps still has to be seen.
                if line.len() == 1 {
                    path.line_to(place(first) + point(LINE, px(0.0)));
                }
                let mut area = PathBuilder::fill();
                area.move_to(point(place(first).x, bounds.bottom()));
                area.line_to(place(first));
                for &next in line.iter().skip(1) {
                    path.line_to(place(next));
                    area.line_to(place(next));
                }
                area.line_to(point(place(last).x, bounds.bottom()));
                area.close();
                // Both fail for something without any extent, which nobody would see.
                if let Ok(area) = area.build() {
                    window.paint_path(area, color.alpha(FILL));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size_full()
}

/// The lines between the edges, which have a border already.
fn paint_grid(bounds: Bounds<Pixels>, color: Rgba, window: &mut Window) {
    let line = px(1.0);
    for column in 1..COLUMNS {
        let x = bounds.size.width * (f32::from(column) / f32::from(COLUMNS));
        let place = bounds.origin + point(x.floor(), px(0.0));
        let line = Bounds::new(place, size(line, bounds.size.height));
        window.paint_quad(fill(line, color));
    }
    for row in 1..ROWS {
        let y = bounds.size.height * (f32::from(row) / f32::from(ROWS));
        let place = bounds.origin + point(px(0.0), y.floor());
        let line = Bounds::new(place, size(bounds.size.width, line));
        window.paint_quad(fill(line, color));
    }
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
