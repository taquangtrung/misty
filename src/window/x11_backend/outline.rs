//! The outline of a window with rounded corners, for a desktop that blends
//! none together: what is left clear there would show black.

use x11rb::errors::ConnectionError;
use x11rb::protocol::shape::{ConnectionExt, SK, SO};
use x11rb::protocol::xproto::{ClipOrdering, Rectangle};

use super::super::PhysicalSize;
use super::server::Server;
use super::window::shortened;

// ========================================================================
// Functions
// ========================================================================

/// Cuts the corners of `window`, `size` large, round by `radius` pixels,
/// where the server can.
pub(super) fn round_corners(
    server: &Server,
    window: u32,
    size: PhysicalSize<u32>,
    radius: f64,
) -> Result<(), ConnectionError> {
    if !server.shapes || radius < 1.0 {
        return Ok(());
    }
    server.connection.shape_rectangles(
        SO::SET,
        SK::BOUNDING,
        ClipOrdering::UNSORTED,
        window,
        0,
        0,
        &rounded(size, radius),
    )?;
    Ok(())
}

/// The rectangles that make up a box of `size` with corners rounded by
/// `radius`: one for each row of pixels at a corner, one for all between.
fn rounded(size: PhysicalSize<u32>, radius: f64) -> Vec<Rectangle> {
    let radius = radius.min(f64::from(size.width.min(size.height)) / 2.0);
    let rows = radius.ceil() as u32;
    let row = |y: u32, height: u32, inset: u32| Rectangle {
        height: shortened(height),
        width: shortened(size.width - 2 * inset),
        x: i16::try_from(inset).unwrap_or(i16::MAX),
        y: i16::try_from(y).unwrap_or(i16::MAX),
    };
    let corners = (0..rows).flat_map(|y| {
        // How far the middle of the row is from the corner's center.
        let away = (radius - f64::from(y) - 0.5).max(0.0);
        let inset = (radius - (radius * radius - away * away).sqrt()).round() as u32;
        [row(y, 1, inset), row(size.height - 1 - y, 1, inset)]
    });
    let between = size.height.saturating_sub(2 * rows);
    let middle = (between > 0).then(|| row(rows, between, 0));
    corners.chain(middle).collect()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_corners_are_cut_and_every_other_pixel_is_kept_once() {
        let size = PhysicalSize::new(20, 12);
        let count = |radius: f64, x: i32, y: i32| {
            let holds = |area: &&Rectangle| {
                let (left, top) = (i32::from(area.x), i32::from(area.y));
                (left..left + i32::from(area.width)).contains(&x)
                    && (top..top + i32::from(area.height)).contains(&y)
            };
            rounded(size, radius).iter().filter(holds).count()
        };
        for (x, y) in [(0, 0), (19, 0), (0, 11), (19, 11), (1, 0), (0, 1)] {
            assert_eq!(count(4.0, x, y), 0, "{x}, {y} is outside the corner");
        }
        for (x, y) in [(4, 0), (0, 4), (2, 2), (10, 6), (19, 6), (15, 11)] {
            assert_eq!(count(4.0, x, y), 1, "{x}, {y} is in the box");
        }
        // Rounder than it is high: two half circles, nothing past them.
        assert_eq!((count(50.0, 0, 0), count(50.0, 0, 6)), (0, 1));
    }
}
