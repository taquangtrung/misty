//! Where a popup goes that is placed by misty and not by the desktop: beside
//! its anchor, and on the display.

use super::{PhysicalPosition, PhysicalSize, PopupAttributes, PopupEdge};

// ========================================================================
// Data Structures
// ========================================================================

/// Where a popup is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    /// Its top left corner, in the window it belongs to.
    pub(super) position: PhysicalPosition<i32>,
    pub(super) size: PhysicalSize<u32>,
    /// Where the content of its window was when it was last placed.
    pub(super) window_position: PhysicalPosition<i32>,
}

/// A rectangle of the desktop, by its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Area {
    pub(super) bottom: i32,
    pub(super) left: i32,
    pub(super) right: i32,
    pub(super) top: i32,
}

// ========================================================================
// Place Implementations
// ========================================================================

impl Place {
    /// Where a popup with `attributes` goes over a window whose content is at
    /// `window_position`, within what `room_around` gives for its anchor.
    pub(super) fn beside<E>(
        window_position: PhysicalPosition<i32>,
        attributes: &PopupAttributes,
        room_around: impl FnOnce(Area) -> Result<Area, E>,
    ) -> Result<Self, E> {
        let PopupAttributes {
            anchor_position,
            anchor_size,
            corner_radius: _,
            edge,
            from_right,
            margin: _,
            size,
        } = *attributes;
        let left = window_position.x + anchor_position.x.round() as i32;
        let top = window_position.y + anchor_position.y.round() as i32;
        let anchor = Area {
            bottom: top + anchor_size.height.round() as i32,
            left,
            right: left + anchor_size.width.round() as i32,
            top,
        };
        // Rounded up, so nothing at the edge is cut.
        let size = (
            (size.width.ceil() as i32).max(1),
            (size.height.ceil() as i32).max(1),
        );
        let room = room_around(anchor)?;
        let area = match from_right {
            true => place(edge, anchor.mirrored(), size, room.mirrored()).mirrored(),
            false => place(edge, anchor, size, room),
        };
        Ok(Self {
            position: PhysicalPosition::new(
                area.left - window_position.x,
                area.top - window_position.y,
            ),
            size: PhysicalSize::new(
                (area.right - area.left).unsigned_abs(),
                (area.bottom - area.top).unsigned_abs(),
            ),
            window_position,
        })
    }

    /// Its top left corner on the desktop, across and down.
    pub(super) fn on_the_desktop(&self) -> (i32, i32) {
        (
            self.window_position.x + self.position.x,
            self.window_position.y + self.position.y,
        )
    }
}

// ========================================================================
// Area Implementations
// ========================================================================

impl Area {
    /// It with left and right the other way around, about the left edge of
    /// the desktop.
    fn mirrored(self) -> Self {
        Self {
            left: -self.right,
            right: -self.left,
            ..self
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Where a popup of `size`, its width and height, goes: at `edge` of
/// `anchor`, or at the opposite edge when only there `room` holds it; then
/// moved, and made smaller, as far as it takes to be in `room`.
fn place(edge: PopupEdge, anchor: Area, (width, height): (i32, i32), room: Area) -> Area {
    let first_that_fits = |starts: [i32; 2], length: i32, from: i32, to: i32| {
        let fits = |start: &i32| *start >= from && start + length <= to;
        starts.into_iter().find(fits).unwrap_or(starts[0])
    };
    let above = anchor.top - height;
    let below = anchor.bottom;
    let (left, top) = match edge {
        PopupEdge::Above => (
            anchor.left,
            first_that_fits([above, below], height, room.top, room.bottom),
        ),
        PopupEdge::Below => (
            anchor.left,
            first_that_fits([below, above], height, room.top, room.bottom),
        ),
        PopupEdge::Right => (
            first_that_fits(
                [anchor.right, anchor.left - width],
                width,
                room.left,
                room.right,
            ),
            anchor.top,
        ),
    };
    let width = width.min(room.right - room.left);
    let height = height.min(room.bottom - room.top);
    let left = left.clamp(room.left, room.right - width);
    let top = top.clamp(room.top, room.bottom - height);
    Area {
        bottom: top + height,
        left,
        right: left + width,
        top,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The area from `left` and `top`, `width` and `height` large.
    fn area(left: i32, top: i32, width: i32, height: i32) -> Area {
        Area {
            bottom: top + height,
            left,
            right: left + width,
            top,
        }
    }

    #[test]
    fn test_a_popup_of_a_window_read_from_the_right_is_the_mirror_image() {
        let place_from = |from_right: bool, edge: PopupEdge, left: f64| {
            let attributes = PopupAttributes {
                anchor_position: PhysicalPosition::new(left, 100.0),
                anchor_size: PhysicalSize::new(80.0, 24.0),
                corner_radius: 0.0,
                edge,
                from_right,
                margin: 0.0,
                size: PhysicalSize::new(200.0, 300.0),
            };
            let window = PhysicalPosition::new(0, 0);
            let room = |_| Ok::<_, ()>(area(0, 0, 1000, 800));
            let place = Place::beside(window, &attributes, room).expect("a place");
            place.position.x
        };
        assert_eq!(place_from(false, PopupEdge::Below, 400.0), 400);
        assert_eq!(place_from(true, PopupEdge::Below, 400.0), 280);
        assert_eq!(place_from(true, PopupEdge::Below, 50.0), 0, "slid in");
        assert_eq!(place_from(true, PopupEdge::Right, 400.0), 200);
        assert_eq!(place_from(true, PopupEdge::Right, 50.0), 130, "flipped");
    }

    #[test]
    fn test_a_popup_flips_then_slides_then_shrinks_to_stay_on_its_display() {
        // The second display of a desktop, under a panel.
        let room = area(1920, 30, 1280, 994);
        let menu = (200, 300);
        let button = area(2000, 100, 80, 24);
        assert_eq!(
            place(PopupEdge::Below, button, menu, room),
            area(2000, 124, 200, 300)
        );
        let low = area(2000, 900, 80, 24);
        assert_eq!(
            place(PopupEdge::Below, low, menu, room),
            area(2000, 600, 200, 300)
        );
        assert_eq!(
            place(PopupEdge::Above, button, menu, room),
            area(2000, 124, 200, 300)
        );
        let far = area(3150, 100, 40, 24);
        assert_eq!(
            place(PopupEdge::Below, far, menu, room),
            area(3000, 124, 200, 300),
            "slid back from the right"
        );
        assert_eq!(
            place(PopupEdge::Right, far, menu, room),
            area(2950, 100, 200, 300)
        );
        assert_eq!(
            place(PopupEdge::Right, area(2000, 1000, 80, 24), menu, room),
            area(2080, 724, 200, 300),
            "slid up from the bottom"
        );
        assert_eq!(
            place(PopupEdge::Below, button, (200, 2000), room),
            area(2000, 30, 200, 994),
            "as tall as there is room for"
        );
    }
}
