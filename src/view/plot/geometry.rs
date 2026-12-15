//! A plot's geometry, apart from drawing: round tick steps, where a point
//! and a value fall on screen, and a long line thinned to what the pixels
//! can show.

use super::super::super::base::geometry::Point;

// ========================================================================
// Constants
// ========================================================================

/// The round multiples a tick step is made of, within each power of ten.
const NICE_STEPS: [f64; 3] = [1.0, 2.0, 5.0];

/// The base a step's power is of.
const DECADE: f64 = 10.0;

/// The room left above and below the values of a pane, as a share of
/// their range, so a line never touches the pane's edge.
const RANGE_PADDING: f64 = 0.05;

/// The most decimals a tick label shows, however fine its step.
const MAX_DECIMALS: usize = 6;

// ========================================================================
// Data Structures
// ========================================================================

/// Where each point of a plot's visible run sits across its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct XScale {
    /// The first point shown.
    pub(crate) first: usize,
    /// How many points are shown.
    pub(crate) len: usize,
    /// The left edge of the first point's slot.
    pub(crate) left: f32,
    /// How wide each point's slot is.
    pub(crate) slot: f32,
}

/// Where values fall down a pane: `high` at its top, `low` at its bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct YScale {
    /// The pane's height.
    pub(crate) height: f32,
    /// The value at the bottom.
    pub(crate) high: f64,
    /// The value at the top.
    pub(crate) low: f64,
    /// The pane's top.
    pub(crate) top: f32,
}

/// The values a pane spans, bottom to top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ValueRange {
    /// The value at the top.
    pub(crate) high: f64,
    /// The value at the bottom.
    pub(crate) low: f64,
}

// ========================================================================
// ValueRange Implementations
// ========================================================================

impl ValueRange {
    /// The range spanning every one of `values`, padded so none sits on an
    /// edge, or `None` when there is no value.
    pub(crate) fn spanning(values: impl IntoIterator<Item = f64>) -> Option<Self> {
        let (low, high) = values.into_iter().filter(|value| value.is_finite()).fold(
            None,
            |range: Option<(f64, f64)>, value| {
                Some(range.map_or((value, value), |(low, high)| {
                    (low.min(value), high.max(value))
                }))
            },
        )?;
        let padding = match high > low {
            true => (high - low) * RANGE_PADDING,
            // A flat run still needs a range to be drawn in.
            false => high.abs().max(1.0) * RANGE_PADDING,
        };
        Some(Self {
            high: high + padding,
            low: low - padding,
        })
    }
}

// ========================================================================
// XScale Implementations
// ========================================================================

impl XScale {
    /// The middle of point `index`'s slot.
    pub(crate) fn center(&self, index: usize) -> f32 {
        let offset = index.saturating_sub(self.first) as f32;
        self.left + self.slot * (offset + 0.5)
    }

    /// The point whose slot holds `x`, if one is shown there.
    pub(crate) fn index_at(&self, x: f32) -> Option<usize> {
        if self.slot <= 0.0 || x < self.left {
            return None;
        }
        let offset = ((x - self.left) / self.slot) as usize;
        (offset < self.len).then_some(self.first + offset)
    }
}

// ========================================================================
// YScale Implementations
// ========================================================================

impl YScale {
    /// The scale putting `range` down a pane from `top`, `height` tall.
    pub(crate) fn new(range: ValueRange, top: f32, height: f32) -> Self {
        Self {
            height,
            high: range.high,
            low: range.low,
            top,
        }
    }

    /// Where `value` falls.
    pub(crate) fn y_of(&self, value: f64) -> f32 {
        let span = self.high - self.low;
        let share = match span > 0.0 {
            true => (self.high - value) / span,
            false => 0.5,
        };
        self.top + share as f32 * self.height
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The tick values between `low` and `high` at a round step (1, 2, or 5
/// times a power of ten) dividing the range into about `most` parts.
pub(crate) fn nice_ticks(low: f64, high: f64, most: usize) -> Vec<f64> {
    let Some(step) = nice_step(low, high, most) else {
        return Vec::new();
    };
    let first = (low / step).ceil() as i64;
    let last = (high / step).floor() as i64;
    (first..=last).map(|n| n as f64 * step).collect()
}

/// The smallest round step that divides `low` to `high` into at most
/// `most` parts.
pub(crate) fn nice_step(low: f64, high: f64, most: usize) -> Option<f64> {
    let span = high - low;
    if most == 0 || !span.is_finite() || span <= 0.0 {
        return None;
    }
    let raw = span / most as f64;
    let power = DECADE.powf(raw.log10().floor());
    let multiple = NICE_STEPS
        .iter()
        .chain(&[DECADE])
        .find(|nice| *nice * power >= raw)
        .copied()
        .unwrap_or(DECADE);
    Some(multiple * power)
}

/// How many decimals a label of a value on a grid of `step` needs.
pub(crate) fn decimals_for(step: f64) -> usize {
    match step > 0.0 && step < 1.0 {
        true => (-step.log10().floor() as usize).min(MAX_DECIMALS),
        false => 0,
    }
}

/// The round count of points (1, 2, or 5 times a power of ten) between
/// two labels along the bottom, so labels `room` wide never overlap at
/// `slot` per point.
pub(crate) fn label_every(slot: f32, room: f32) -> usize {
    if slot <= 0.0 {
        return usize::MAX;
    }
    let mut power = 1;
    loop {
        for multiple in [1, 2, 5] {
            let every = multiple * power;
            if every as f32 * slot >= room {
                return every;
            }
        }
        power = power.saturating_mul(10);
    }
}

/// `points` (left to right) thinned to at most four a pixel column, the
/// first, the lowest, the highest, and the last of each, so a line through
/// them looks as the whole would, however many points crowd a column.
pub(crate) fn thin(points: &[Point]) -> Vec<Point> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < points.len() {
        let column = points[start].x.floor();
        let end = points[start..]
            .iter()
            .position(|point| point.x.floor() != column)
            .map_or(points.len(), |offset| start + offset);
        push_column(&mut out, &points[start..end]);
        start = end;
    }
    out
}

/// Adds the first, extremes, and last of one column's `points` to `out`,
/// in the order they came, each once.
fn push_column(out: &mut Vec<Point>, points: &[Point]) {
    let by_y = |a: &&Point, b: &&Point| a.y.total_cmp(&b.y);
    let (Some(lowest), Some(highest)) = (points.iter().min_by(by_y), points.iter().max_by(by_y))
    else {
        return;
    };
    let kept = points.iter().filter(|point| {
        std::ptr::eq(*point, &points[0])
            || std::ptr::eq(*point, lowest)
            || std::ptr::eq(*point, highest)
            || std::ptr::eq(*point, &points[points.len() - 1])
    });
    out.extend(kept.copied());
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ticks_fall_on_round_steps_within_the_range() {
        assert_eq!(nice_ticks(0.3, 9.7, 5), [2.0, 4.0, 6.0, 8.0]);
        assert_eq!(
            nice_ticks(100.0, 300.0, 4),
            [100.0, 150.0, 200.0, 250.0, 300.0]
        );
        assert!(nice_ticks(5.0, 5.0, 4).is_empty(), "no range, no ticks");
    }

    #[test]
    fn test_steps_are_one_two_or_five_times_a_power_of_ten() {
        let close = |step: Option<f64>, want: f64| {
            step.is_some_and(|step| (step - want).abs() < want * 1e-9)
        };
        assert!(close(nice_step(0.0, 0.07, 4), 0.02));
        assert!(close(nice_step(0.0, 3_000_000.0, 3), 1_000_000.0));
        assert_eq!(nice_step(0.0, 1.0, 0), None);
    }

    #[test]
    fn test_labels_show_the_decimals_their_step_needs() {
        assert_eq!(decimals_for(0.05), 2);
        assert_eq!(decimals_for(0.5), 1);
        assert_eq!(decimals_for(5.0), 0);
    }

    #[test]
    fn test_bottom_labels_space_out_at_round_counts() {
        assert_eq!(label_every(10.0, 60.0), 10);
        assert_eq!(label_every(40.0, 60.0), 2);
        assert_eq!(label_every(80.0, 60.0), 1);
    }

    #[test]
    fn test_a_range_is_padded_and_skips_what_is_not_a_number() {
        let range = ValueRange::spanning([10.0, f64::NAN, 20.0]).expect("values");
        assert!((range.low - 9.5).abs() < 1e-9 && (range.high - 20.5).abs() < 1e-9);
        assert_eq!(ValueRange::spanning([]), None);
        let flat = ValueRange::spanning([4.0]).expect("a value");
        assert!(flat.high > flat.low);
    }

    #[test]
    fn test_a_point_is_found_by_its_slot_and_drawn_at_its_middle() {
        let scale = XScale {
            first: 100,
            len: 10,
            left: 50.0,
            slot: 8.0,
        };
        assert_eq!(scale.center(100), 54.0);
        assert_eq!(scale.index_at(50.0), Some(100));
        assert_eq!(scale.index_at(129.9), Some(109));
        assert_eq!(scale.index_at(130.0), None, "past the last slot");
        assert_eq!(scale.index_at(49.0), None, "before the first");
    }

    #[test]
    fn test_higher_values_sit_higher() {
        let range = ValueRange {
            high: 20.0,
            low: 10.0,
        };
        let scale = YScale::new(range, 100.0, 50.0);
        assert_eq!(scale.y_of(20.0), 100.0);
        assert_eq!(scale.y_of(10.0), 150.0);
    }

    #[test]
    fn test_thinning_keeps_each_columns_first_extremes_and_last() {
        let crowded = [
            Point::new(0.1, 5.0),
            Point::new(0.2, 1.0),
            Point::new(0.3, 7.0),
            Point::new(0.4, 6.0),
            Point::new(0.5, 4.0),
            Point::new(1.2, 3.0),
        ];
        assert_eq!(
            thin(&crowded),
            [
                Point::new(0.1, 5.0),
                Point::new(0.2, 1.0),
                Point::new(0.3, 7.0),
                Point::new(0.5, 4.0),
                Point::new(1.2, 3.0),
            ]
        );
    }
}
