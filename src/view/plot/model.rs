//! What a plot shows: its panes, the series in each, and the window onto
//! the points the app keeps between frames.

use std::ops::Range;

use super::super::super::base::theme::ThemeToken;
use super::super::super::render::any_icon::AnyIcon;

// ========================================================================
// Constants
// ========================================================================

/// The fewest points a plot zooms in to.
const MIN_SPAN: usize = 5;

// ========================================================================
// Data Structures
// ========================================================================

/// Something that happened at a point of a [`plot`](crate::view::plot),
/// such as a release or a payment: an icon under the point's first series,
/// and a line on the point card.
#[derive(Clone)]
pub struct Mark<'a> {
    /// The icon.
    pub(crate) icon: AnyIcon,
    /// The point it is at.
    pub(crate) point: usize,
    /// What happened.
    pub(crate) text: &'a str,
    /// The icon's color.
    pub(crate) tone: ThemeToken,
}

/// One period of a price: where it opened, its extremes, and where it
/// closed, drawn by [`Series::candles`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ohlc {
    /// The last price.
    pub close: f64,
    /// The highest price.
    pub high: f64,
    /// The lowest price.
    pub low: f64,
    /// The first price.
    pub open: f64,
}

/// The icons a point card puts before a candle's prices, the close's saying
/// whether the period rose, in the color it did. A price given none shows
/// none.
///
/// ```
/// use misty::Icon;
/// use misty::view::OhlcIcons;
///
/// let icons = OhlcIcons::new()
///     .high(Icon::ArrowUp)
///     .low(Icon::ArrowDown)
///     .rising(Icon::ChevronUp)
///     .falling(Icon::ChevronDown);
/// # let _ = icons;
/// ```
#[derive(Clone, Debug, Default)]
pub struct OhlcIcons {
    /// The close of a period that fell.
    pub(crate) falling: Option<AnyIcon>,
    /// The highest price.
    pub(crate) high: Option<AnyIcon>,
    /// The lowest price.
    pub(crate) low: Option<AnyIcon>,
    /// The first price.
    pub(crate) open: Option<AnyIcon>,
    /// The close of a period that rose.
    pub(crate) rising: Option<AnyIcon>,
}

/// A band of a [`plot`](crate::view::plot) sharing its points' positions
/// with the others, holding series over one value axis at its right.
pub struct Pane<'a> {
    /// Writes the pane's values, or `None` for decimals fitting its ticks.
    pub(crate) format: Option<Box<dyn Fn(f64) -> String + 'a>>,
    /// Values marked by a line across the pane, such as an oscillator's
    /// bounds.
    pub(crate) guides: Vec<f64>,
    /// The values the pane spans, or `None` to fit the points shown.
    pub(crate) range: Option<(f64, f64)>,
    /// What the pane draws, first drawn first.
    pub(crate) series: Vec<Series<'a>>,
    /// Its share of the plot's height, against the other panes' shares.
    pub(crate) share: f32,
    /// What its values are counted in, if that needs saying.
    pub(crate) unit: Option<&'a str>,
}

/// A run of values a [`Pane`] draws, one per point of the plot, as a line,
/// an area, columns, or candles.
pub struct Series<'a> {
    /// The icon before its name on the point card.
    pub(crate) icon: Option<AnyIcon>,
    /// How it is drawn and from what.
    pub(crate) kind: SeriesKind<'a>,
    /// What the pane's legend calls it.
    pub(crate) name: Option<&'a str>,
    /// The icons before a candle's prices on the point card.
    pub(crate) price_icons: Option<OhlcIcons>,
    /// Its color, where its kind has one.
    pub(crate) tone: ThemeToken,
}

/// What part of a plot's points the app shows and which one the
/// crosshair is on: the app keeps it and the plot hands back a new one as
/// the user pans, zooms, and points.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlotView {
    /// The point the crosshair is on, if any.
    pub(crate) cursor: Option<usize>,
    /// The last point shown, or `None` to follow the newest as points come.
    pub(crate) end: Option<usize>,
    /// How many points the width shows.
    pub(crate) span: usize,
}

/// How a series is drawn, and the values it is drawn from.
pub(crate) enum SeriesKind<'a> {
    /// A tinted area under a line.
    Area(&'a [Option<f64>]),
    /// A candle a point, rising or falling.
    Candles(&'a [Ohlc]),
    /// A column a point, up from zero.
    Columns(Columns<'a>),
    /// A line through the values, broken where one is missing.
    Line(&'a [Option<f64>]),
}

/// Columns and the colors they are drawn in.
pub(crate) struct Columns<'a> {
    /// What color each column takes.
    pub(crate) tones: ColumnTones<'a>,
    /// The values.
    pub(crate) values: &'a [Option<f64>],
}

/// What color each column of a series takes.
#[derive(Clone, Copy)]
pub(crate) enum ColumnTones<'a> {
    /// The rise color where the point rose, the fall color elsewhere.
    Rising(&'a [bool]),
    /// The rise color above zero, the fall color below.
    Signed,
    /// The series' own color.
    Single,
}

// ========================================================================
// Mark Implementations
// ========================================================================

impl<'a> Mark<'a> {
    /// `text` happening at `point`, shown by `icon` in
    /// the accent color.
    pub fn new(point: usize, icon: impl Into<AnyIcon>, text: &'a str) -> Self {
        Self {
            icon: icon.into(),
            point,
            text,
            tone: ThemeToken::Accent,
        }
    }

    /// This mark's icon in `tone`.
    pub fn tone(self, tone: ThemeToken) -> Self {
        Self { tone, ..self }
    }
}

// ========================================================================
// Ohlc Implementations
// ========================================================================

impl Ohlc {
    /// The period opening at `open`, ranging from `low` to `high`, and
    /// closing at `close`.
    pub fn new(open: f64, high: f64, low: f64, close: f64) -> Self {
        Self {
            close,
            high,
            low,
            open,
        }
    }

    /// Whether it closed at or above where it opened.
    pub fn is_rising(&self) -> bool {
        self.close >= self.open
    }
}

// ========================================================================
// OhlcIcons Implementations
// ========================================================================

impl OhlcIcons {
    /// No icons.
    pub fn new() -> Self {
        Self::default()
    }

    /// These with `icon` before the first price.
    pub fn open(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            open: Some(icon.into()),
            ..self
        }
    }

    /// These with `icon` before the highest price.
    pub fn high(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            high: Some(icon.into()),
            ..self
        }
    }

    /// These with `icon` before the lowest price.
    pub fn low(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            low: Some(icon.into()),
            ..self
        }
    }

    /// These with `icon` before the close of a period that rose.
    pub fn rising(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            rising: Some(icon.into()),
            ..self
        }
    }

    /// These with `icon` before the close of a period that fell.
    pub fn falling(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            falling: Some(icon.into()),
            ..self
        }
    }
}

// ========================================================================
// Pane Implementations
// ========================================================================

impl<'a> Pane<'a> {
    /// An empty pane taking `share` of the plot's height against the
    /// other panes' shares.
    pub fn new(share: f32) -> Self {
        Self {
            format: None,
            guides: Vec::new(),
            range: None,
            series: Vec::new(),
            share,
            unit: None,
        }
    }

    /// This pane drawing `series` too, over the series added before it.
    pub fn series(mut self, series: Series<'a>) -> Self {
        self.series.push(series);
        self
    }

    /// This pane marking `value` with a line across it.
    pub fn guide(mut self, value: f64) -> Self {
        self.guides.push(value);
        self
    }

    /// This pane spanning `low` to `high` whatever the points shown, as
    /// an oscillator's 0 to 100.
    pub fn range(mut self, low: f64, high: f64) -> Self {
        self.range = Some((low, high));
        self
    }

    /// This pane writing its values, on its axis and in its legend, with
    /// `format`.
    pub fn format(mut self, format: impl Fn(f64) -> String + 'a) -> Self {
        self.format = Some(Box::new(format));
        self
    }

    /// This pane counting its values in `unit`, such as `USD` or `ms`,
    /// named over its axis and after each value on the point card.
    pub fn unit(mut self, unit: &'a str) -> Self {
        self.unit = Some(unit);
        self
    }
}

// ========================================================================
// PlotView Implementations
// ========================================================================

impl PlotView {
    /// A view showing the newest `span` points, following new ones as they
    /// come, with no crosshair.
    pub fn new(span: usize) -> Self {
        Self {
            cursor: None,
            end: None,
            span: span.max(MIN_SPAN),
        }
    }

    /// The point the crosshair is on, if any.
    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    /// How many points it shows up to the newest, or `None` once panned
    /// back from it: what a choice of spans over the plot presses in.
    pub fn newest_span(&self) -> Option<usize> {
        self.end.is_none().then_some(self.span)
    }

    /// The points shown of `count`.
    pub(crate) fn visible(&self, count: usize) -> Range<usize> {
        let Some(last) = count.checked_sub(1) else {
            return 0..0;
        };
        let end = self.end.map_or(last, |end| end.min(last));
        (end + 1).saturating_sub(self.span)..end + 1
    }

    /// This view with the crosshair on `cursor`.
    pub(crate) fn with_cursor(self, cursor: Option<usize>) -> Self {
        Self { cursor, ..self }
    }

    /// This view moved `by` points (later for positive) over `count`,
    /// following the newest again once it reaches them.
    pub(crate) fn panned(self, by: isize, count: usize) -> Self {
        let Some(last) = count.checked_sub(1) else {
            return self;
        };
        let shown = self.visible(count);
        let lowest_end = (self.span - 1).min(last);
        let end = (shown.end as isize - 1 + by).clamp(lowest_end as isize, last as isize) as usize;
        Self {
            end: (end < last).then_some(end),
            ..self
        }
    }

    /// This view showing `factor` times as many points (fewer for a factor
    /// under 1), the point `anchor` keeping its place across the width.
    pub(crate) fn zoomed(self, factor: f32, anchor: usize, count: usize) -> Self {
        let Some(last) = count.checked_sub(1) else {
            return self;
        };
        let shown = self.visible(count);
        let span =
            ((self.span as f32 * factor).round() as usize).clamp(MIN_SPAN, count.max(MIN_SPAN));
        let anchor = anchor.clamp(shown.start, shown.end.saturating_sub(1));
        let share = (anchor - shown.start) as f32 / shown.len().max(1) as f32;
        let start = anchor.saturating_sub((share * span as f32).round() as usize);
        let end = (start + span - 1).min(last).max(span.min(count) - 1);
        Self {
            end: (end < last).then_some(end),
            span,
            ..self
        }
    }

    /// This view with the crosshair `step` points from where it is (from
    /// the newest point shown when it is on none), the view moving to keep
    /// it in sight.
    pub(crate) fn stepped(self, step: isize, count: usize) -> Self {
        let shown = self.visible(count);
        let Some(last) = shown.end.checked_sub(1) else {
            return self;
        };
        let from = self.cursor.unwrap_or(last) as isize;
        let cursor = (from + step).clamp(0, count as isize - 1) as usize;
        let moved = match (cursor < shown.start, cursor >= shown.end) {
            (true, _) => self.panned(cursor as isize - shown.start as isize, count),
            (_, true) => self.panned(cursor as isize - last as isize, count),
            (false, false) => self,
        };
        moved.with_cursor(Some(cursor))
    }

    /// This view back on the newest points, with no crosshair.
    pub(crate) fn reset(self) -> Self {
        Self {
            cursor: None,
            end: None,
            ..self
        }
    }
}

// ========================================================================
// Series Implementations
// ========================================================================

impl<'a> Series<'a> {
    /// A line through `values`, one per point, broken where one is
    /// missing, in the data color.
    pub fn line(values: &'a [Option<f64>]) -> Self {
        Self::of(SeriesKind::Line(values))
    }

    /// A line through `values` over a tint of its color down to the
    /// pane's bottom.
    pub fn area(values: &'a [Option<f64>]) -> Self {
        Self::of(SeriesKind::Area(values))
    }

    /// A column a point, up (or down) from zero to its value, in the
    /// series' color.
    pub fn columns(values: &'a [Option<f64>]) -> Self {
        Self::of(SeriesKind::Columns(Columns {
            tones: ColumnTones::Single,
            values,
        }))
    }

    /// Columns in the rise color above zero and the fall color below, as
    /// a histogram of gains and losses.
    pub fn signed_columns(values: &'a [Option<f64>]) -> Self {
        Self::of(SeriesKind::Columns(Columns {
            tones: ColumnTones::Signed,
            values,
        }))
    }

    /// Columns each in the rise color where `rising` says its point rose
    /// and the fall color elsewhere, as traded volume under candles.
    pub fn rising_columns(values: &'a [Option<f64>], rising: &'a [bool]) -> Self {
        Self::of(SeriesKind::Columns(Columns {
            tones: ColumnTones::Rising(rising),
            values,
        }))
    }

    /// A candle a period: a wick from low to high and a body from open to
    /// close, in the rise color where it closed at or above its open and
    /// the fall color elsewhere. The legend and the point card label the
    /// four prices.
    pub fn candles(periods: &'a [Ohlc]) -> Self {
        Self::of(SeriesKind::Candles(periods))
    }

    /// This series called `name` in its pane's legend.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// This series with `icon` before its name on the
    /// point card, in the series' color.
    pub fn icon(mut self, icon: impl Into<AnyIcon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// These candles with `icons` before their prices on the point card.
    pub fn price_icons(mut self, icons: OhlcIcons) -> Self {
        self.price_icons = Some(icons);
        self
    }

    /// This series drawn in `tone`, where its kind has a color of its own.
    pub fn tone(mut self, tone: ThemeToken) -> Self {
        self.tone = tone;
        self
    }

    /// A series of `kind` in the data color, unnamed.
    fn of(kind: SeriesKind<'a>) -> Self {
        Self {
            icon: None,
            kind,
            name: None,
            price_icons: None,
            tone: ThemeToken::Data,
        }
    }

    /// The values at point `index` the pane's range must hold.
    pub(crate) fn extent_at(&self, index: usize) -> Vec<f64> {
        match &self.kind {
            SeriesKind::Area(values) | SeriesKind::Line(values) => {
                values.get(index).copied().flatten().into_iter().collect()
            }
            SeriesKind::Candles(periods) => periods
                .get(index)
                .map(|period| vec![period.low, period.high])
                .unwrap_or_default(),
            // Columns stand on zero, so the range holds it too.
            SeriesKind::Columns(columns) => columns
                .values
                .get(index)
                .copied()
                .flatten()
                .map(|value| vec![0.0, value])
                .unwrap_or_default(),
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_new_view_shows_the_newest_points() {
        let view = PlotView::new(10);
        assert_eq!(view.visible(100), 90..100);
        assert_eq!(view.visible(4), 0..4, "fewer points than the span");
        assert_eq!(view.visible(0), 0..0);
    }

    #[test]
    fn test_panning_stops_at_either_end_and_follows_the_newest_again() {
        let view = PlotView::new(10).panned(-30, 100);
        assert_eq!(view.visible(100), 60..70);
        assert_eq!(view.newest_span(), None, "it shows older ones");
        assert_eq!(view.panned(30, 100).newest_span(), Some(10));
        assert_eq!(
            view.panned(-500, 100).visible(100),
            0..10,
            "held at the start"
        );
        let back = view.panned(500, 100);
        assert_eq!(back.end, None, "back at the end, it follows the newest");
        assert_eq!(back.visible(120), 110..120);
    }

    #[test]
    fn test_zooming_keeps_the_anchor_where_it_was() {
        let view = PlotView::new(20).panned(-40, 100);
        assert_eq!(view.visible(100), 40..60);
        let zoomed = view.zoomed(0.5, 50, 100);
        assert_eq!(
            zoomed.visible(100),
            45..55,
            "the middle point stays in the middle"
        );
        assert_eq!(
            zoomed.zoomed(1000.0, 50, 100).visible(100),
            0..100,
            "at most every point"
        );
    }

    #[test]
    fn test_stepping_the_crosshair_past_the_edge_moves_the_view() {
        let view = PlotView::new(10).stepped(0, 100);
        assert_eq!(view.cursor(), Some(99), "starts on the newest point");
        let view = (0..10).fold(view, |view, _| view.stepped(-1, 100));
        assert_eq!(view.cursor(), Some(89));
        assert_eq!(view.visible(100), 89..99);
        assert_eq!(view.reset(), PlotView::new(10));
    }

    #[test]
    fn test_columns_hold_zero_in_their_range() {
        let values = [Some(5.0)];
        assert_eq!(Series::columns(&values).extent_at(0), [0.0, 5.0]);
        assert!(
            Series::line(&values).extent_at(1).is_empty(),
            "past the end"
        );
    }
}
