//! A line traced through a series of numbers over a tint of its own color,
//! as the sparkline elements and a table's trend cells draw it.

use super::super::app::frame::Frame;
use super::super::base::color::Rgb;
use super::super::base::geometry::{Point, Rect};
use super::super::base::paint::{GradientStop, LinearGradient, Stroke};
use super::super::base::path::VectorPath;

// ========================================================================
// Constants
// ========================================================================

/// How thick a sparkline's line is, in pixels.
const LINE_WIDTH: f32 = 1.5;

/// How strongly a sparkline's area is tinted with its color at the top of
/// its line, of 255: faint, so the line carries the shape; the tint fades
/// out to nothing at the bottom.
const AREA_ALPHA: u8 = 32;

/// Half: where a trendline that never moves runs, of its height.
const HALF: f32 = 0.5;

// ========================================================================
// Functions
// ========================================================================

/// Draws a line through `points` in `color`, the part of `area` under it
/// tinted with the color, fading from the line's highest point to nothing
/// at the bottom.
pub(crate) fn draw_trace(frame: &mut Frame, area: Rect, points: &[Point], color: Rgb) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let mut trace = VectorPath::builder().move_to(*first);
    for point in &points[1..] {
        trace = trace.line_to(*point);
    }
    let area_path = trace
        .clone()
        .line_to(Point::new(last.x, area.y + area.height))
        .line_to(Point::new(first.x, area.y + area.height))
        .close();
    let top = points
        .iter()
        .map(|point| point.y)
        .fold(area.y + area.height, f32::min);
    let fade = LinearGradient {
        end: Point::new(area.x, area.y + area.height),
        start: Point::new(area.x, top),
        stops: vec![
            GradientStop {
                color: color.with_alpha(AREA_ALPHA),
                offset: 0.0,
            },
            GradientStop {
                color: color.with_alpha(0),
                offset: 1.0,
            },
        ],
    };
    frame.fill_path(&area_path.build(), fade);
    frame.stroke_path(&trace.build(), &Stroke::new(LINE_WIDTH), color);
}

/// Where each of `values` falls in `area`: evenly across its width, the
/// lowest at the bottom and the highest at the top, all in the middle
/// when they are equal. Values that are not numbers are left out.
pub(crate) fn trend_points(area: Rect, values: &[f32]) -> Vec<Point> {
    let finite = || values.iter().copied().filter(|value| value.is_finite());
    let (Some(low), Some(high)) = (finite().reduce(f32::min), finite().reduce(f32::max)) else {
        return Vec::new();
    };
    let span = high - low;
    let step = area.width / values.len().saturating_sub(1).max(1) as f32;
    values
        .iter()
        .enumerate()
        .filter(|(_, value)| value.is_finite())
        .map(|(at, value)| {
            let share = match span > 0.0 {
                true => (value - low) / span,
                false => HALF,
            };
            Point::new(
                area.x + step * at as f32,
                area.y + area.height * (1.0 - share),
            )
        })
        .collect()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_trendline_spans_its_area_from_its_own_low_to_its_high() {
        let area = Rect::new(10.0, 0.0, 100.0, 50.0);
        let points = trend_points(area, &[1600.0, 1700.0, 1650.0]);
        assert_eq!(
            points,
            [
                Point::new(10.0, 50.0),
                Point::new(60.0, 0.0),
                Point::new(110.0, 25.0)
            ]
        );
    }

    #[test]
    fn test_a_flat_trendline_runs_across_the_middle_and_skips_gaps() {
        let area = Rect::new(0.0, 0.0, 100.0, 50.0);
        let points = trend_points(area, &[7.0, f32::NAN, 7.0]);
        assert_eq!(points, [Point::new(0.0, 25.0), Point::new(100.0, 25.0)]);
        assert!(trend_points(area, &[]).is_empty());
    }
}
