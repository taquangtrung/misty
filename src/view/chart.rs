//! Elements that show numbers as shapes, for a dashboard's cards: a
//! [`meter`] filled a share of the way in a color that says how it reads,
//! a [`sparkline`] tracing a load over time from zero, and a [`trendline`]
//! tracing a series between its own low and high. Each is drawn in the
//! room its place gives it, a row tall unless the app sets its height.

use super::super::base::box_style::BoxStyle;
use super::super::base::geometry::{Point, Rect};
use super::super::base::theme::ThemeToken;
use super::super::widgets::trace::{draw_trace, trend_points};
use super::custom::canvas;
use super::element::Element;
use super::props::Extent;

// ========================================================================
// Constants
// ========================================================================

/// How tall a meter's bar is, as a share of the row it is drawn in.
const METER_SHARE: f32 = 0.5;

/// How many rows tall a sparkline is unless the app says otherwise.
const SPARKLINE_ROWS: f32 = 3.0;

// ========================================================================
// Functions
// ========================================================================

/// A bar `fraction` (0 to 1, held there) of the way along, in the theme's
/// `tone` color over a track: a share used (a core's load, a disk's
/// space), its color saying how it reads (the accent, the warning color
/// past a mark). A row tall, as wide as its place makes it.
pub fn meter<'a, A: 'static>(fraction: f32, tone: ThemeToken) -> Element<'a, A> {
    let bar: Element<'a, A> = canvas(move |frame, area, theme| {
        let (track, filled) = meter_rects(area, fraction);
        let radius = track.height / 2.0;
        let style = |color: ThemeToken| BoxStyle {
            border: None,
            corner_radius: radius,
            fill: theme.color(color).into(),
            shadow: None,
        };
        frame.draw_box(track, &style(ThemeToken::Control));
        if filled.width > 0.0 {
            frame.draw_box(filled, &style(tone));
        }
    })
    .into();
    bar.height(Extent::Text(1.0))
}

/// A line through `values` over time on an axis of `capacity` readings,
/// the newest at the right edge and each older one a step to its left, so
/// a history still filling takes only its share at the right and the rest
/// stays empty, as a system monitor's graph scrolls; past `capacity`, the
/// line spans the whole width. Scaled so `ceiling` (or the largest value,
/// where that is larger) reaches the top and 0 the bottom, in the theme's
/// `tone` color over a tint of it: a load's history. Three rows tall unless
/// its height is set.
pub fn sparkline<'a, A: 'static>(
    values: &'a [f32],
    capacity: usize,
    ceiling: f32,
    tone: ThemeToken,
) -> Element<'a, A> {
    let line: Element<'a, A> = canvas(move |frame, area, theme| {
        let points = spark_points(area, values, capacity, ceiling);
        draw_trace(frame, area, &points, theme.color(tone));
    })
    .left_to_right()
    .into();
    line.height(Extent::Text(SPARKLINE_ROWS))
}

/// A line through `values` in order across its whole width, its lowest
/// value at the bottom and its highest at the top, in the theme's `tone`
/// color over a tint of it: a price's recent course on a market card,
/// where the change matters and zero does not. A series that never moves
/// runs across the middle. Three rows tall unless its height is set.
pub fn trendline<'a, A: 'static>(values: &'a [f32], tone: ThemeToken) -> Element<'a, A> {
    let line: Element<'a, A> = canvas(move |frame, area, theme| {
        let points = trend_points(area, values);
        draw_trace(frame, area, &points, theme.color(tone));
    })
    .left_to_right()
    .into();
    line.height(Extent::Text(SPARKLINE_ROWS))
}

/// The track of a meter drawn over `area` and its filled part
/// `fraction` of the way along: a bar centered down the area.
fn meter_rects(area: Rect, fraction: f32) -> (Rect, Rect) {
    let height = (area.height * METER_SHARE).round().max(1.0);
    let y = (area.y + (area.height - height) / 2.0).round();
    let track = Rect::new(area.x, y, area.width, height);
    let fraction = fraction.clamp(0.0, 1.0);
    let filled = Rect::new(area.x, y, (area.width * fraction).round(), height);
    (track, filled)
}

/// Where each of `values` falls in `area`, evenly across it, `ceiling`
/// (or the largest value) at the top and 0 at the bottom.
fn spark_points(area: Rect, values: &[f32], capacity: usize, ceiling: f32) -> Vec<Point> {
    let top = values.iter().copied().fold(ceiling, f32::max);
    if top <= 0.0 {
        return Vec::new();
    }
    let step = area.width / capacity.max(values.len()).saturating_sub(1).max(1) as f32;
    let right = area.x + area.width;
    let last = values.len().saturating_sub(1);
    values
        .iter()
        .enumerate()
        .map(|(at, value)| {
            let x = right - step * (last - at) as f32;
            let share = value.clamp(0.0, top) / top;
            Point::new(x, area.y + area.height * (1.0 - share))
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
    fn test_a_meter_fills_its_share_held_to_the_track() {
        let area = Rect::new(10.0, 0.0, 100.0, 20.0);
        let (track, filled) = meter_rects(area, 0.25);
        assert_eq!(track, Rect::new(10.0, 5.0, 100.0, 10.0));
        assert_eq!(filled.width, 25.0);
        assert_eq!(meter_rects(area, 3.0).1.width, 100.0, "held at full");
        assert_eq!(meter_rects(area, -1.0).1.width, 0.0, "and at empty");
    }

    #[test]
    fn test_a_sparkline_spans_its_area_the_ceiling_at_the_top() {
        let area = Rect::new(0.0, 0.0, 100.0, 50.0);
        let points = spark_points(area, &[0.0, 50.0, 100.0], 3, 100.0);
        assert_eq!(
            points,
            [
                Point::new(0.0, 50.0),
                Point::new(50.0, 25.0),
                Point::new(100.0, 0.0)
            ]
        );
        let over = spark_points(area, &[0.0, 200.0], 2, 100.0);
        assert_eq!(over[1].y, 0.0, "a value past the ceiling raises it");
        assert!(
            spark_points(area, &[0.0, 0.0], 2, 0.0).is_empty(),
            "nothing to scale"
        );
    }

    #[test]
    fn test_a_history_still_filling_takes_only_its_share_at_the_right() {
        let area = Rect::new(0.0, 0.0, 100.0, 50.0);
        // Two readings of a line holding eleven: ten steps of 10 wide.
        let points = spark_points(area, &[50.0, 100.0], 11, 100.0);
        assert_eq!(points, [Point::new(90.0, 25.0), Point::new(100.0, 0.0)]);
        let full: Vec<f32> = (0..20).map(|at| at as f32).collect();
        let points = spark_points(area, &full, 11, 100.0);
        assert_eq!(points[0].x, 0.0, "more than it holds spans the width");
        assert_eq!(points[19].x, 100.0);
    }
}
