//! The desktop's places. AppKit counts points up from the bottom left corner
//! of the first display; misty counts pixels down from its top left one.

use objc2_app_kit::NSScreen;
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::super::popup_place::Area;
use super::super::{Monitor, PhysicalPosition, PhysicalSize};
use super::app::main_thread;

// ========================================================================
// Functions
// ========================================================================

/// The displays there are now.
pub(super) fn monitors() -> Vec<Monitor> {
    let height = first_height();
    let monitor_of = |screen: &NSScreen| {
        let scale_factor = screen.backingScaleFactor();
        let area = area_of(screen.frame(), scale_factor, height);
        Monitor {
            position: PhysicalPosition::new(area.left, area.top),
            scale_factor,
            size: PhysicalSize::new(
                (area.right - area.left).unsigned_abs(),
                (area.bottom - area.top).unsigned_abs(),
            ),
        }
    };
    NSScreen::screens(main_thread())
        .iter()
        .map(|screen| monitor_of(&screen))
        .collect()
}

/// Where the top left corner of `rect` is, in pixels of `scale_factor`.
pub(super) fn corner_of(rect: NSRect, scale_factor: f64) -> PhysicalPosition<i32> {
    let area = area_of(rect, scale_factor, first_height());
    PhysicalPosition::new(area.left, area.top)
}

/// The place in AppKit's points of `x` and `y`, points counted down.
pub(super) fn point_at(x: f64, y: f64) -> NSPoint {
    NSPoint::new(x, first_height() - y)
}

/// The rectangle in AppKit's points that starts at the pixels `x` and `y`
/// and is `size` large.
pub(super) fn rect_at((x, y): (i32, i32), size: PhysicalSize<u32>, scale_factor: f64) -> NSRect {
    rect_of((x, y), size, scale_factor, first_height())
}

/// The part of the display with most of `anchor` that windows may cover,
/// all in pixels of `scale_factor`.
pub(super) fn room_around(anchor: Area, scale_factor: f64) -> Area {
    let height = first_height();
    let middle = (
        (anchor.left + anchor.right) / 2,
        (anchor.top + anchor.bottom) / 2,
    );
    let distance = |area: Area| {
        let away = |at: i32, from: i32, to: i32| i64::from((from - at).max(at - to).max(0));
        away(middle.0, area.left, area.right) + away(middle.1, area.top, area.bottom)
    };
    NSScreen::screens(main_thread())
        .iter()
        .min_by_key(|screen| distance(area_of(screen.frame(), scale_factor, height)))
        .map_or(anchor, |screen| {
            area_of(screen.visibleFrame(), scale_factor, height)
        })
}

/// How high the first display is, in points.
fn first_height() -> f64 {
    let screens = NSScreen::screens(main_thread());
    screens
        .firstObject()
        .map_or(0.0, |screen| screen.frame().size.height)
}

/// The pixels of `scale_factor` that `rect` covers on a desktop whose first
/// display is `height` points high.
fn area_of(rect: NSRect, scale_factor: f64, height: f64) -> Area {
    let pixels = |points: f64| (points * scale_factor).round() as i32;
    let top = height - rect.origin.y - rect.size.height;
    Area {
        bottom: pixels(top + rect.size.height),
        left: pixels(rect.origin.x),
        right: pixels(rect.origin.x + rect.size.width),
        top: pixels(top),
    }
}

/// The rectangle that starts at the pixels `x` and `y` and is `size` large,
/// on a desktop whose first display is `height` points high.
fn rect_of((x, y): (i32, i32), size: PhysicalSize<u32>, scale_factor: f64, height: f64) -> NSRect {
    let points = |pixels: f64| pixels / scale_factor;
    let size = NSSize::new(points(size.width.into()), points(size.height.into()));
    let bottom = height - points(y.into()) - size.height;
    NSRect::new(NSPoint::new(points(x.into()), bottom), size)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_places_are_counted_down_and_back_up() {
        // 100 by 50 points, 30 from the left and 20 from the top.
        let rect = NSRect::new(NSPoint::new(30.0, 730.0), NSSize::new(100.0, 50.0));
        let area = area_of(rect, 2.0, 800.0);
        let expected = Area {
            bottom: 140,
            left: 60,
            right: 260,
            top: 40,
        };
        assert_eq!(area, expected);
        assert_eq!(
            rect_of((60, 40), PhysicalSize::new(200, 100), 2.0, 800.0),
            rect
        );
    }

    #[test]
    fn test_a_display_above_the_first_is_at_places_below_zero() {
        let rect = NSRect::new(NSPoint::new(0.0, 800.0), NSSize::new(100.0, 50.0));
        assert_eq!(area_of(rect, 1.0, 800.0).top, -50);
    }
}
