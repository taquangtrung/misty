//! Drawing a plot: its panes stacked over a row of point labels, each with
//! a grid, a value axis at the right under its unit, its series, and a
//! legend, and the
//! crosshair through them all, a dot where it crosses each line, and, when
//! the plot asks for it, a card beside it reading the point's values.

use super::super::super::app::frame::Frame;
use super::super::super::base::color::Rgb;
use super::super::super::base::geometry::{Point, Rect};
use super::super::super::base::paint::Stroke;
use super::super::super::base::path::VectorPath;
use super::super::super::base::styled::{Span, StyledText};
use super::super::super::base::theme::{Theme, ThemeToken};
use super::super::super::render::any_icon::AnyIcon;
use super::super::super::widgets::label::{
    draw_styled_label, label_space, label_width, styled_label_width,
};
use super::Plot;
use super::geometry::{ValueRange, XScale, YScale, decimals_for, label_every, nice_ticks, thin};
use super::model::{ColumnTones, Columns, Mark, Ohlc, OhlcIcons, Pane, Series, SeriesKind};

// ========================================================================
// Constants
// ========================================================================

/// The room between two panes, in logical pixels.
const PANE_GAP: f32 = 6.0;

/// The rows of text a tick needs at least, so labels never crowd.
const ROWS_PER_TICK: f32 = 2.5;

/// The label spaces left around a value label in the axis.
const AXIS_PADDING_SPACES: f32 = 2.0;

/// The label spaces the crosshair's tag along the bottom adds around its
/// label.
const LABEL_GAP_SPACES: f32 = 2.0;

/// The label spaces left at least between two labels along the bottom:
/// one, so dates read apart without thinning them more than they need.
const LABEL_SPACING_SPACES: f32 = 1.0;

/// The dash and gap of a grid line, in logical pixels.
const GRID_DASH: [f32; 2] = [2.0, 3.0];

/// The width of grid lines, guides, and the crosshair, in logical pixels.
const RULE_WIDTH: f32 = 1.0;

/// The width of a series' line, in logical pixels.
const LINE_WIDTH: f32 = 1.5;

/// How strongly an area is tinted with its line's color, of 255.
const AREA_ALPHA: u8 = 48;

/// How opaque columns are, of 255, so lines over them stay legible.
const COLUMN_ALPHA: u8 = 160;

/// The share of its slot a column or a candle's body fills.
const BODY_SHARE: f32 = 0.7;

/// The width of a candle's wick, in logical pixels.
const WICK_WIDTH: f32 = 1.0;

/// The decimals a legend shows past its axis's.
const LEGEND_EXTRA_DECIMALS: usize = 2;

/// The space between a legend's entries, in cell columns.
const LEGEND_GAP: &str = "  ";

/// The radius of the dot where the crosshair crosses a line, in logical
/// pixels.
const DOT_RADIUS: f32 = 3.0;

/// The width of the ring around a dot, in the plot's background, that
/// keeps it clear of the line under it, in logical pixels.
const DOT_RING: f32 = 1.5;

/// The space inside a point card around its text, in label spaces.
const CARD_PADDING_SPACES: f32 = 1.0;

/// The space between the crosshair and a point card, in label spaces.
const CARD_GAP_SPACES: f32 = 1.0;

/// What a point card puts between a series' name, its value, and its unit.
const CARD_SEPARATOR: &str = " ";

/// The side of a point card's icon, as a share of a line's height.
const CARD_ICON_SHARE: f32 = 0.8;

/// The side of a mark's icon, as a share of a line's height.
const MARK_ICON_SHARE: f32 = 0.9;

/// The room between a mark and its point, and around the mark's icon, in
/// logical pixels.
const MARK_GAP: f32 = 4.0;
const MARK_PADDING: f32 = 2.0;

/// Half, for centers.
const HALF: f32 = 0.5;

// ========================================================================
// Data Structures
// ========================================================================

/// An icon and the color it is drawn in.
type Tinted<'a> = (&'a AnyIcon, ThemeToken);

/// A line of the point card.
struct CardLine<'a> {
    /// The icon before it.
    icon: Option<Tinted<'a>>,
    /// Its words.
    text: StyledText,
}

/// What a series says of a point: one value, or one of a candle's prices.
struct Reading<'t> {
    /// The icon before it on the point card.
    icon: Option<Tinted<'t>>,
    /// Which of a candle's prices it is.
    label: Option<&'t str>,
    /// The value, as the pane writes it.
    value: String,
}

/// Where a plot was drawn, for working out what the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlotLayout {
    /// The area the points are drawn across, the axis and labels outside it.
    pub(crate) data: Rect,
    /// Where each point sits across it.
    pub(crate) x: XScale,
}

/// One pane as laid out: where its values go and how its axis reads.
struct PaneLayout<'p, 'a> {
    /// How many decimals its labels show, unless the pane formats them.
    decimals: usize,
    /// The pane.
    pane: &'p Pane<'a>,
    /// Its whole band, legend included.
    rect: Rect,
    /// The values its grid marks.
    ticks: Vec<f64>,
    /// Where its values fall, below its legend; `None` with nothing to show.
    y: Option<YScale>,
}

// ========================================================================
// PaneLayout Implementations
// ========================================================================

impl PaneLayout<'_, '_> {
    /// `value` as the pane's axis writes it.
    fn label(&self, value: f64) -> String {
        self.write(value, self.decimals)
    }

    /// `value` as the pane's legend writes it: finer than the axis, which
    /// only needs to tell its grid lines apart.
    fn reading(&self, value: f64) -> String {
        self.write(value, self.decimals + LEGEND_EXTRA_DECIMALS)
    }

    /// `value` in the pane's own format, else with `decimals`.
    fn write(&self, value: f64, decimals: usize) -> String {
        match &self.pane.format {
            Some(format) => format(value),
            None => format!("{value:.decimals$}"),
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Draws `plot` in `rect`, its point card by the `pointer` when it is
/// over the data, returning where its points went, or `None` when it has
/// none to show.
pub(crate) fn draw_plot<A>(
    plot: &Plot<'_, A>,
    frame: &mut Frame,
    rect: Rect,
    theme: &Theme,
    pointer: Option<Point>,
) -> Option<PlotLayout> {
    let shown = plot.view.visible(plot.count);
    if shown.is_empty() || plot.panes.is_empty() {
        return None;
    }
    let metrics = frame.cell_metrics();
    let data_height = (rect.height - metrics.height).max(0.0);
    let mut panes = lay_out_panes(
        frame,
        plot,
        Rect::new(rect.x, rect.y, rect.width, data_height),
    );
    let widest = panes
        .iter()
        .flat_map(|pane| {
            pane.ticks
                .iter()
                .map(|tick| pane.label(*tick))
                .chain(pane.pane.unit.map(str::to_owned))
                .map(|label| label_width(frame, theme, &label))
        })
        .fold(0.0, f32::max);
    let axis = (widest + AXIS_PADDING_SPACES * label_space(frame, theme)).ceil();
    let data = Rect::new(rect.x, rect.y, (rect.width - axis).max(0.0), data_height);
    for pane in &mut panes {
        pane.rect.width = data.width;
    }
    let x = XScale {
        first: shown.start,
        len: shown.len(),
        left: data.x,
        slot: data.width / shown.len() as f32,
    };
    let layout = PlotLayout { data, x };
    for (index, pane) in panes.iter().enumerate() {
        draw_pane(frame, theme, plot, &layout, pane, index > 0, rect);
    }
    if let Some(pane) = panes.first() {
        draw_marks(frame, theme, &layout, pane, &plot.marks);
    }
    let cursor = plot.view.cursor.filter(|cursor| shown.contains(cursor));
    let tag = cursor.map(|cursor| cursor_tag(frame, theme, plot, &layout, rect, cursor));
    draw_point_labels(frame, theme, plot, &layout, rect, tag);
    if let (Some(cursor), Some(tag)) = (cursor, tag) {
        draw_crosshair(frame, theme, plot, &layout, cursor, tag);
        draw_dots(frame, theme, &layout, &panes, cursor);
        if plot.point_card {
            draw_point_card(frame, theme, plot, &layout, &panes, (cursor, pointer));
        }
    }
    Some(layout)
}

/// Splits `area` among the plot's panes by their shares, and fits each
/// pane's values and ticks.
fn lay_out_panes<'p, 'a, A>(
    frame: &Frame,
    plot: &'p Plot<'a, A>,
    area: Rect,
) -> Vec<PaneLayout<'p, 'a>> {
    let pixel = frame.scale_factor() as f32;
    let row = frame.cell_metrics().height;
    let gaps = PANE_GAP * pixel * plot.panes.len().saturating_sub(1) as f32;
    let room = (area.height - gaps).max(0.0);
    let total: f32 = plot.panes.iter().map(|pane| pane.share.max(0.0)).sum();
    let shown = plot.view.visible(plot.count);
    let mut top = area.y;
    plot.panes
        .iter()
        .map(|pane| {
            let share = match total > 0.0 {
                true => pane.share.max(0.0) / total,
                false => 1.0 / plot.panes.len() as f32,
            };
            let rect = Rect::new(area.x, top, area.width, room * share);
            top += rect.height + PANE_GAP * pixel;
            let values = Rect::new(
                rect.x,
                rect.y + row,
                rect.width,
                (rect.height - row).max(0.0),
            );
            let range = match pane.range {
                Some((low, high)) => Some(ValueRange { high, low }),
                None => ValueRange::spanning(
                    shown
                        .clone()
                        .flat_map(|index| {
                            pane.series
                                .iter()
                                .flat_map(move |series| series.extent_at(index))
                        })
                        .chain(pane.guides.iter().copied()),
                ),
            };
            let most = (values.height / (row * ROWS_PER_TICK)).floor().max(1.0) as usize;
            let ticks =
                range.map_or_else(Vec::new, |range| nice_ticks(range.low, range.high, most));
            let step = match ticks.as_slice() {
                [first, second, ..] => second - first,
                [_] | [] => 1.0,
            };
            PaneLayout {
                decimals: decimals_for(step),
                pane,
                rect,
                ticks,
                y: range.map(|range| YScale::new(range, values.y, values.height)),
            }
        })
        .collect()
}

/// Draws one pane: its grid and axis, guides, series, and legend, with a
/// rule above it when `ruled`.
fn draw_pane<A>(
    frame: &mut Frame,
    theme: &Theme,
    plot: &Plot<'_, A>,
    layout: &PlotLayout,
    pane: &PaneLayout<'_, '_>,
    ruled: bool,
    bounds: Rect,
) {
    let pixel = frame.scale_factor() as f32;
    if ruled {
        let y = pane.rect.y.round() - PANE_GAP * pixel * HALF;
        rule(
            frame,
            theme.color(ThemeToken::Border),
            &Stroke::new(RULE_WIDTH * pixel),
            pane.rect.x,
            y,
            pane.rect.width,
        );
    }
    if let Some(y) = pane.y {
        draw_axis(frame, theme, layout, pane, &y, bounds);
        frame.clipped(pane.rect, |frame| {
            for series in &pane.pane.series {
                draw_series(frame, theme, layout, &y, series);
            }
        });
    }
    let at = plot
        .view
        .cursor
        .unwrap_or(layout.x.first + layout.x.len - 1);
    draw_legend(frame, theme, pane, at);
}

/// Draws the pane's grid lines and guides across the data, and its tick
/// labels in the axis between the data and the right of `bounds`.
fn draw_axis(
    frame: &mut Frame,
    theme: &Theme,
    layout: &PlotLayout,
    pane: &PaneLayout<'_, '_>,
    y: &YScale,
    bounds: Rect,
) {
    let pixel = frame.scale_factor() as f32;
    let metrics = frame.cell_metrics();
    let grid =
        Stroke::new(RULE_WIDTH * pixel).with_dash(&GRID_DASH.map(|length| length * pixel), 0.0);
    let left = layout.data.x + layout.data.width;
    let axis = Rect::new(
        left,
        pane.rect.y,
        bounds.x + bounds.width - left,
        pane.rect.height,
    );
    // The unit has the legend's row, which the tick labels stay clear of.
    let mut highest = axis.y;
    if let Some(unit) = pane.pane.unit {
        let label = StyledText::new().with(Span::new(unit, ThemeToken::Muted.into()));
        let origin = Point::new(axis.x + label_space(frame, theme), axis.y);
        draw_styled_label(frame, theme, &label, origin, axis);
        highest += metrics.height;
    }
    for tick in &pane.ticks {
        let at = y.y_of(*tick).round() + HALF;
        rule(
            frame,
            theme.color(ThemeToken::Border),
            &grid,
            layout.data.x,
            at,
            layout.data.width,
        );
        let label = StyledText::new().with(Span::new(pane.label(*tick), ThemeToken::Muted.into()));
        // A tick at the pane's edge keeps its label inside the pane.
        let lowest = (axis.y + axis.height - metrics.height).max(highest);
        let top = (at - metrics.height * HALF).clamp(highest, lowest);
        let origin = Point::new(axis.x + label_space(frame, theme), top);
        draw_styled_label(frame, theme, &label, origin, axis);
    }
    let solid = Stroke::new(RULE_WIDTH * pixel);
    for guide in &pane.pane.guides {
        let at = y.y_of(*guide).round() + HALF;
        rule(
            frame,
            theme.color(ThemeToken::Muted),
            &solid,
            layout.data.x,
            at,
            layout.data.width,
        );
    }
}

/// Draws `series` over the points shown.
fn draw_series(
    frame: &mut Frame,
    theme: &Theme,
    layout: &PlotLayout,
    y: &YScale,
    series: &Series<'_>,
) {
    match &series.kind {
        SeriesKind::Area(values) => draw_line(frame, theme, layout, y, values, series.tone, true),
        SeriesKind::Candles(periods) => draw_candles(frame, theme, layout, y, periods),
        SeriesKind::Columns(columns) => draw_columns(frame, theme, layout, y, columns, series.tone),
        SeriesKind::Line(values) => draw_line(frame, theme, layout, y, values, series.tone, false),
    }
}

/// Draws a line through `values`, broken where one is missing, over a
/// tint down to the pane's bottom when `filled`.
fn draw_line(
    frame: &mut Frame,
    theme: &Theme,
    layout: &PlotLayout,
    y: &YScale,
    values: &[Option<f64>],
    tone: ThemeToken,
    filled: bool,
) {
    let color = theme.color(tone);
    let stroke = Stroke::new(LINE_WIDTH * frame.scale_factor() as f32);
    let bottom = y.top + y.height;
    let shown = layout.x.first..layout.x.first + layout.x.len;
    let mut run: Vec<Point> = Vec::new();
    let flush = |frame: &mut Frame, run: &mut Vec<Point>| {
        let points = thin(run);
        if let (true, Some(first), Some(last)) = (filled, points.first(), points.last()) {
            let mut area = VectorPath::builder().move_to(*first);
            for point in &points[1..] {
                area = area.line_to(*point);
            }
            let area = area
                .line_to(Point::new(last.x, bottom))
                .line_to(Point::new(first.x, bottom))
                .close()
                .build();
            frame.fill_path(&area, color.with_alpha(AREA_ALPHA));
        }
        if points.len() > 1 {
            frame.stroke_path(&VectorPath::polyline(&points), &stroke, color);
        }
        run.clear();
    };
    for index in shown {
        match values.get(index).copied().flatten() {
            Some(value) => run.push(Point::new(layout.x.center(index), y.y_of(value))),
            None => flush(frame, &mut run),
        }
    }
    flush(frame, &mut run);
}

/// Draws a column a point, from zero to its value.
fn draw_columns(
    frame: &mut Frame,
    theme: &Theme,
    layout: &PlotLayout,
    y: &YScale,
    columns: &Columns<'_>,
    tone: ThemeToken,
) {
    let pixel = frame.scale_factor() as f32;
    let width = (layout.x.slot * BODY_SHARE).max(pixel);
    let base = y.y_of(0.0);
    for index in layout.x.first..layout.x.first + layout.x.len {
        let Some(value) = columns.values.get(index).copied().flatten() else {
            continue;
        };
        let token = match columns.tones {
            ColumnTones::Rising(rising) => direction(rising.get(index).copied().unwrap_or(true)),
            ColumnTones::Signed => direction(value >= 0.0),
            ColumnTones::Single => tone,
        };
        let top = y.y_of(value);
        let column = Rect::new(
            layout.x.center(index) - width * HALF,
            top.min(base),
            width,
            (top - base).abs(),
        );
        frame.fill_rect(column, theme.color(token).with_alpha(COLUMN_ALPHA));
    }
}

/// Draws a candle a period: its wick, and its body from open to close.
fn draw_candles(
    frame: &mut Frame,
    theme: &Theme,
    layout: &PlotLayout,
    y: &YScale,
    periods: &[Ohlc],
) {
    let pixel = frame.scale_factor() as f32;
    let wick = (WICK_WIDTH * pixel).round().max(1.0);
    let body = (layout.x.slot * BODY_SHARE).max(wick);
    for index in layout.x.first..layout.x.first + layout.x.len {
        let Some(period) = periods.get(index) else {
            continue;
        };
        let color = theme.color(direction(period.is_rising()));
        let center = layout.x.center(index);
        let (high, low) = (y.y_of(period.high), y.y_of(period.low));
        frame.fill_rect(
            Rect::new((center - wick * HALF).round(), high, wick, low - high),
            color,
        );
        let top = y.y_of(period.open.max(period.close));
        let height = (y.y_of(period.open.min(period.close)) - top).max(pixel);
        frame.fill_rect(Rect::new(center - body * HALF, top, body, height), color);
    }
}

/// Draws the pane's legend along its top: each named series and its value
/// at point `at`.
fn draw_legend(frame: &mut Frame, theme: &Theme, pane: &PaneLayout<'_, '_>, at: usize) {
    let mut legend = StyledText::new();
    for series in &pane.pane.series {
        let Some(name) = series.name else {
            continue;
        };
        legend = legend.with(Span::new(format!("{name} "), name_tone(series).into()));
        for reading in readings_at(theme, pane, series, at) {
            if let Some(label) = reading.label {
                legend = legend.with(Span::new(format!("{label} "), ThemeToken::Muted.into()));
            }
            legend = legend
                .with(Span::new(reading.value, ThemeToken::Foreground.into()))
                .with(Span::new(LEGEND_GAP, ThemeToken::Muted.into()));
        }
    }
    let row = frame.cell_metrics().height;
    let strip = Rect::new(pane.rect.x, pane.rect.y, pane.rect.width, row);
    draw_styled_label(
        frame,
        theme,
        &legend.with_ellipsis(),
        Point::new(strip.x, strip.y),
        strip,
    );
}

/// Draws the points' labels along the bottom, spaced so none overlap,
/// leaving out those the crosshair's `tag` would cover.
fn draw_point_labels<A>(
    frame: &mut Frame,
    theme: &Theme,
    plot: &Plot<'_, A>,
    layout: &PlotLayout,
    rect: Rect,
    tag: Option<Rect>,
) {
    let metrics = frame.cell_metrics();
    let row = Rect::new(
        rect.x,
        layout.data.y + layout.data.height,
        layout.data.width,
        metrics.height,
    );
    let sample = label_width(
        frame,
        theme,
        &plot.label_of(layout.x.first + layout.x.len - 1),
    );
    let room = sample + LABEL_SPACING_SPACES * label_space(frame, theme);
    let every = label_every(layout.x.slot, room);
    for index in layout.x.first..layout.x.first + layout.x.len {
        if index % every != 0 {
            continue;
        }
        let label = plot.label_of(index);
        let width = label_width(frame, theme, &label);
        let left = layout.x.center(index) - width * HALF;
        let is_covered = tag.is_some_and(|tag| left < tag.x + tag.width && tag.x < left + width);
        if is_covered || left < row.x || left + width > row.x + row.width {
            continue;
        }
        let text = StyledText::new().with(Span::new(label, ThemeToken::Muted.into()));
        draw_styled_label(frame, theme, &text, Point::new(left, row.y), row);
    }
}

/// Where the crosshair's label of point `cursor` goes along the bottom:
/// centered under it, held inside the data's width.
fn cursor_tag<A>(
    frame: &Frame,
    theme: &Theme,
    plot: &Plot<'_, A>,
    layout: &PlotLayout,
    rect: Rect,
    cursor: usize,
) -> Rect {
    let metrics = frame.cell_metrics();
    let x = layout.x.center(cursor);
    let width = (label_width(frame, theme, &plot.label_of(cursor))
        + LABEL_GAP_SPACES * label_space(frame, theme))
    .ceil();
    let left = (x - width * HALF).clamp(rect.x, (rect.x + layout.data.width - width).max(rect.x));
    Rect::new(
        left,
        layout.data.y + layout.data.height,
        width,
        metrics.height,
    )
}

/// Draws the crosshair at point `cursor`: a line down every pane, and the
/// point's label in `tag` along the bottom.
fn draw_crosshair<A>(
    frame: &mut Frame,
    theme: &Theme,
    plot: &Plot<'_, A>,
    layout: &PlotLayout,
    cursor: usize,
    tag: Rect,
) {
    let pixel = frame.scale_factor() as f32;
    let x = layout.x.center(cursor).round() + HALF;
    let line = VectorPath::polyline(&[
        Point::new(x, layout.data.y),
        Point::new(x, layout.data.y + layout.data.height),
    ]);
    frame.stroke_path(
        &line,
        &Stroke::new(RULE_WIDTH * pixel),
        theme.color(ThemeToken::Muted),
    );
    frame.fill_rect(tag, theme.color(ThemeToken::Raised));
    let text = StyledText::new().with(Span::new(
        plot.label_of(cursor),
        ThemeToken::Foreground.into(),
    ));
    let origin = Point::new(
        tag.x + label_space(frame, theme) * HALF * LABEL_GAP_SPACES,
        tag.y,
    );
    draw_styled_label(frame, theme, &text, origin, tag);
}

/// What `series` reads at point `at` in `pane`'s format: its value, or a
/// candle's open, high, low, and close in the theme's words; nothing where
/// it has no value.
fn readings_at<'t>(
    theme: &'t Theme,
    pane: &PaneLayout<'_, '_>,
    series: &'t Series<'_>,
    at: usize,
) -> Vec<Reading<'t>> {
    let values = match &series.kind {
        SeriesKind::Area(values) | SeriesKind::Line(values) => values,
        SeriesKind::Candles(periods) => {
            return periods.get(at).map_or_else(Vec::new, |period| {
                candle_readings(theme, pane, series.price_icons.as_ref(), period)
            });
        }
        SeriesKind::Columns(columns) => columns.values,
    };
    let value = values.get(at).copied().flatten();
    value
        .map(|value| Reading {
            icon: series.icon.as_ref().map(|icon| (icon, series.tone)),
            label: None,
            value: pane.reading(value),
        })
        .into_iter()
        .collect()
}

/// The open, high, low, and close of `period`, each after its one of
/// `icons`.
fn candle_readings<'t>(
    theme: &'t Theme,
    pane: &PaneLayout<'_, '_>,
    icons: Option<&'t OhlcIcons>,
    period: &Ohlc,
) -> Vec<Reading<'t>> {
    let words = &theme.strings;
    let muted = |icon: &'t Option<AnyIcon>| Some((icon.as_ref()?, ThemeToken::Muted));
    let close = |icons: &'t OhlcIcons| {
        let is_rising = period.is_rising();
        let icon = match is_rising {
            true => &icons.rising,
            false => &icons.falling,
        };
        Some((icon.as_ref()?, direction(is_rising)))
    };
    [
        (
            icons.and_then(|icons| muted(&icons.open)),
            &words.price_open,
            period.open,
        ),
        (
            icons.and_then(|icons| muted(&icons.high)),
            &words.price_high,
            period.high,
        ),
        (
            icons.and_then(|icons| muted(&icons.low)),
            &words.price_low,
            period.low,
        ),
        (icons.and_then(close), &words.price_close, period.close),
    ]
    .map(|(icon, label, value)| Reading {
        icon,
        label: Some(label),
        value: pane.reading(value),
    })
    .into()
}

/// The color `series` is named in: its own, but a candle series', whose
/// candles rise and fall in two, in the foreground.
fn name_tone(series: &Series<'_>) -> ThemeToken {
    match series.kind {
        SeriesKind::Candles(_) => ThemeToken::Foreground,
        SeriesKind::Area(_) | SeriesKind::Columns(_) | SeriesKind::Line(_) => series.tone,
    }
}

/// Draws a dot where the crosshair at point `cursor` crosses each line and
/// area of `panes`, in the line's color, ringed in the background.
fn draw_dots(
    frame: &mut Frame,
    theme: &Theme,
    layout: &PlotLayout,
    panes: &[PaneLayout<'_, '_>],
    cursor: usize,
) {
    let pixel = frame.scale_factor() as f32;
    let x = layout.x.center(cursor);
    let ring = Stroke::new(DOT_RING * pixel);
    for pane in panes {
        let Some(y) = pane.y else {
            continue;
        };
        for series in &pane.pane.series {
            let (SeriesKind::Area(values) | SeriesKind::Line(values)) = &series.kind else {
                continue;
            };
            let Some(value) = values.get(cursor).copied().flatten() else {
                continue;
            };
            let dot = VectorPath::circle(Point::new(x, y.y_of(value)), DOT_RADIUS * pixel);
            frame.fill_path(&dot, theme.color(series.tone));
            frame.stroke_path(&dot, &ring, theme.background);
        }
    }
}

/// Draws `marks` on `pane`: each an icon on a raised disc under what the
/// first series shows at its point, or over it with no room under. One
/// that would touch the mark before it is left out.
fn draw_marks(
    frame: &mut Frame,
    theme: &Theme,
    layout: &PlotLayout,
    pane: &PaneLayout<'_, '_>,
    marks: &[Mark<'_>],
) {
    let (Some(y), Some(series)) = (pane.y, pane.pane.series.first()) else {
        return;
    };
    let pixel = frame.scale_factor() as f32;
    let side = (frame.cell_metrics().height * MARK_ICON_SHARE).round();
    let radius = side * HALF + MARK_PADDING * pixel;
    let gap = MARK_GAP * pixel;
    let shown = layout.x.first..layout.x.first + layout.x.len;
    let mut marks: Vec<&Mark<'_>> = marks
        .iter()
        .filter(|mark| shown.contains(&mark.point))
        .collect();
    marks.sort_by_key(|mark| mark.point);
    let mut free = f32::NEG_INFINITY;
    for mark in marks {
        let x = layout.x.center(mark.point);
        let extent = series.extent_at(mark.point);
        let Some(low) = extent.iter().copied().reduce(f64::min) else {
            continue;
        };
        if x - radius < free {
            continue;
        }
        free = x + radius;
        let high = extent.iter().copied().fold(low, f64::max);
        let under = y.y_of(low) + gap + radius;
        let center = match under + radius <= y.top + y.height {
            true => under,
            false => y.y_of(high) - gap - radius,
        };
        let disc = VectorPath::circle(Point::new(x, center), radius);
        frame.fill_path(&disc, theme.color(ThemeToken::Raised));
        let corner = ((x - side * HALF).round(), (center - side * HALF).round());
        let at = Rect::new(corner.0, corner.1, side, side);
        frame.draw_icon(&mark.icon, at, theme, theme.color(mark.tone));
    }
}

/// Draws the point card of point `cursor`: the point's label, then each
/// named series of `panes` and what it reads there in its pane's unit, a
/// line for each of a candle's prices, then what happened there, on a
/// raised floating box. It follows the `pointer` over the data as a tooltip does, below
/// and to the right of it unless there is no room there; with no pointer
/// (the keyboard moved the crosshair) it sits at the top of the data
/// beside the crosshair.
fn draw_point_card<A>(
    frame: &mut Frame,
    theme: &Theme,
    plot: &Plot<'_, A>,
    layout: &PlotLayout,
    panes: &[PaneLayout<'_, '_>],
    (cursor, pointer): (usize, Option<Point>),
) {
    let metrics = frame.cell_metrics();
    let title = StyledText::new().with(Span::new(
        plot.label_of(cursor),
        ThemeToken::Foreground.into(),
    ));
    let mut lines = vec![CardLine {
        icon: plot
            .label_icon
            .as_ref()
            .map(|icon| (icon, ThemeToken::Muted)),
        text: title,
    }];
    for pane in panes {
        for series in &pane.pane.series {
            let Some(name) = series.name else {
                continue;
            };
            for reading in readings_at(theme, pane, series, cursor) {
                let label = reading.label.unwrap_or(name);
                let mut line = StyledText::new()
                    .with(Span::new(label.to_owned(), name_tone(series).into()))
                    .with(Span::new(CARD_SEPARATOR, ThemeToken::Muted.into()))
                    .with(Span::new(reading.value, ThemeToken::Foreground.into()));
                if let Some(unit) = pane.pane.unit {
                    line = line.with(Span::new(
                        format!("{CARD_SEPARATOR}{unit}"),
                        ThemeToken::Muted.into(),
                    ));
                }
                lines.push(CardLine {
                    icon: reading.icon,
                    text: line,
                });
            }
        }
    }
    let happened = plot.marks.iter().filter(|mark| mark.point == cursor);
    lines.extend(happened.map(|mark| CardLine {
        icon: Some((&mark.icon, mark.tone)),
        text: StyledText::new().with(Span::new(mark.text, ThemeToken::Foreground.into())),
    }));
    let widest = lines
        .iter()
        .map(|line| styled_label_width(frame, theme, &line.text))
        .fold(0.0, f32::max);
    let space = label_space(frame, theme);
    let padding = (space * CARD_PADDING_SPACES).round();
    // One line's icon indents them all, so the words start in a column.
    let side = (metrics.height * CARD_ICON_SHARE).round();
    let indent = match lines.iter().any(|line| line.icon.is_some()) {
        true => side + space,
        false => 0.0,
    };
    let width = (indent + widest + 2.0 * padding).ceil();
    let height = lines.len() as f32 * metrics.height + 2.0 * padding;
    let gap = space * CARD_GAP_SPACES;
    let data = layout.data;
    let height = height.min(data.height);
    let x = pointer.map_or_else(|| layout.x.center(cursor), |pointer| pointer.x);
    let left = beside(x, width, gap, (data.x, data.x + data.width));
    let top = match pointer {
        Some(pointer) => beside(pointer.y, height, gap, (data.y, data.y + data.height)),
        None => data.y + metrics.height,
    };
    let card = Rect::new(left.round(), top.round(), width, height);
    let style = theme
        .shape
        .floating_box(theme.raised, theme.border, frame.scale_factor());
    frame.draw_box(card, &style);
    for (row, line) in lines.iter().enumerate() {
        let origin = Point::new(
            card.x + padding + indent,
            card.y + padding + row as f32 * metrics.height,
        );
        if let Some((icon, tone)) = line.icon {
            let top = (origin.y + (metrics.height - side) * HALF).round();
            let at = Rect::new((card.x + padding).round(), top, side, side);
            frame.draw_icon(icon, at, theme, theme.color(tone));
        }
        draw_styled_label(frame, theme, &line.text, origin, card);
    }
}

/// Where a box `size` long starts along one axis to sit `gap` past `at`,
/// or `gap` before it when it would pass the end of `room` (its start and
/// end), held inside the room where it fits.
fn beside(at: f32, size: f32, gap: f32, (start, end): (f32, f32)) -> f32 {
    match at + gap + size <= end {
        true => at + gap,
        false => (at - gap - size).max(start),
    }
}

/// Draws a horizontal line `width` long from `left` at height `y`.
fn rule(frame: &mut Frame, color: Rgb, stroke: &Stroke, left: f32, y: f32, width: f32) {
    let line = VectorPath::polyline(&[Point::new(left, y), Point::new(left + width, y)]);
    frame.stroke_path(&line, stroke, color);
}

/// The color of a point that rose, or of one that fell.
fn direction(is_rising: bool) -> ThemeToken {
    match is_rising {
        true => ThemeToken::Rise,
        false => ThemeToken::Fall,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The room a card goes in along one axis: from 0 to 100.
    const ROOM: (f32, f32) = (0.0, 100.0);

    #[test]
    fn test_a_card_sits_past_the_pointer_flips_before_it_at_the_end_and_stays_in() {
        assert_eq!(beside(10.0, 30.0, 4.0, ROOM), 14.0, "past it, with room");
        assert_eq!(beside(80.0, 30.0, 4.0, ROOM), 46.0, "before it, at the end");
        assert_eq!(
            beside(20.0, 90.0, 4.0, ROOM),
            0.0,
            "held in, room for neither"
        );
    }
}
