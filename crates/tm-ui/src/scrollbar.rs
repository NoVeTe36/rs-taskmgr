//! Where the thumb of a scroll bar is. Lengths are in pixels.

/// Small enough for a long list, and still easy to grab.
const SHORTEST_THUMB: f32 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thumb {
    pub top: f32,
    pub height: f32,
    /// How far the content moves for each pixel of the thumb.
    pub ratio: f32,
}

/// `None` when everything fits. `offset` is how far the content has been scrolled down.
#[must_use]
pub fn thumb(view: f32, content: f32, offset: f32) -> Option<Thumb> {
    if view <= 0.0 || content <= view {
        return None;
    }
    let height = (view * view / content).max(SHORTEST_THUMB).min(view);
    let (travel, hidden) = (view - height, content - view);
    if travel <= 0.0 {
        return None;
    }
    let ratio = hidden / travel;
    Some(Thumb {
        top: offset.clamp(0.0, hidden) / ratio,
        height,
        ratio,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_thumb_when_everything_fits() {
        assert_eq!(thumb(100.0, 100.0, 0.0), None);
        assert_eq!(thumb(0.0, 100.0, 0.0), None);
        assert_eq!(thumb(20.0, 100.0, 0.0), None, "no room for a thumb");
    }

    #[test]
    fn thumb_goes_from_top_to_bottom() {
        let at = |offset| thumb(100.0, 200.0, offset).unwrap();
        assert_eq!((at(0.0).top, at(0.0).height), (0.0, 50.0));
        assert_eq!(at(50.0).top, 25.0);
        assert_eq!(at(100.0).top, 50.0);
        assert_eq!(at(999.0).top, 50.0, "the list just got shorter");
        assert_eq!(at(0.0).ratio, 2.0);
    }

    #[test]
    fn thumb_of_a_long_list_can_still_be_grabbed() {
        let end = thumb(500.0, 1_000_000.0, 1_000_000.0 - 500.0).unwrap();
        assert_eq!(end.height, SHORTEST_THUMB);
        assert!((end.top + end.height - 500.0).abs() < 0.01, "{end:?}");
    }
}
