//! [`CompletionList`]: the popup of matches an editor offers while the user
//! types, under the cell the completed text starts at (above it when there
//! is no room below), each row a match's kind letter on a chip tinted in
//! its color, its label with the characters typed marked, its detail, and
//! the source it came from, dimmed at the right, the selected match lit,
//! its documentation in a card beside the list. Its words are in the frame's label font
//! ([`Frame::label_font`]); an editor offering code draws it inside
//! [`Frame::with_label_font`] for the cell grid.
//!
//! The list shows what the app gives it and the match the app selects (an
//! editor's own completion keys move the selection), scrolling to keep the
//! selected one in sight, at most ten rows at a time
//! ([`CompletionList::with_rows`]). A click on a
//! row chooses that match, which [`Widget::handle`] returns.
//!
//! Use a `CompletionList` for matches offered while the user types: it
//! sizes itself to them and hangs from the text they complete. For a list
//! the app lays over its own view, on its cell grid, with rows that nest
//! and fold (an outline), use a [`DropList`](crate::widgets::DropList).

use super::super::app::context::EventCx;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::box_style::BoxStyle;
use super::super::base::color::Rgba;
use super::super::base::fuzzy;
use super::super::base::geometry::{Point, Rect};
use super::super::base::list::scroll_to_show;
use super::super::base::look::{Interaction, Role};
use super::super::base::styled::{Span, StyledText, TextColor};
use super::super::base::theme::{Shape, Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::super::render::paragraph::Paragraph;
use super::label::{draw_styled_label, fit_label, label_space, label_width, styled_label_width};
use super::popup::{Popup, PopupSide};

// ========================================================================
// Constants
// ========================================================================

/// The narrowest the popup's text is drawn, in [`label_space`] units, so
/// short matches sit in a readable box.
const MIN_WIDTH_SPACES: f32 = 28.0;

/// The most rows shown at once unless told otherwise
/// ([`CompletionList::with_rows`]); more scroll.
const MAX_ROWS: usize = 10;

/// The widest a label is shown, in [`label_space`] units; a longer one
/// ends in an ellipsis.
const MAX_LABEL_SPACES: f32 = 40.0;

/// The widest a detail is shown, in [`label_space`] units.
const MAX_DETAIL_SPACES: f32 = 30.0;

/// The space after a row's kind letter, in [`label_space`] units.
const KIND_GAP_SPACES: f32 = 1.0;

/// The space between a label and its detail, and between the detail and
/// the source, in [`label_space`] units.
const DETAIL_GAP_SPACES: f32 = 2.0;

/// The widest a source is shown, in [`label_space`] units.
const MAX_SOURCE_SPACES: f32 = 12.0;

/// Maximum corner radius of the completion popup, in logical pixels.
pub(crate) const POPUP_CORNER_RADIUS: u16 = 2;

/// How tall a kind letter's chip is, as a share of a row's line.
const CHIP_SHARE: f32 = 0.9;

/// How much of a kind's color tints its chip.
const CHIP_TINT: f32 = 0.22;

/// Maximum corner radius of a kind's chip, in logical pixels.
const CHIP_CORNER_RADIUS: u16 = 2;

/// How wide the scroll thumb is, in logical pixels.
const THUMB_WIDTH: f32 = 3.0;

/// The widest a documentation card's text runs, in [`label_space`] units:
/// one width whatever the match, so stepping through them holds it still.
const MAX_DOC_SPACES: f32 = 52.0;

/// The narrowest a documentation card beside the list is, in
/// [`label_space`] units, before it goes under or over the list instead.
const MIN_DOC_SPACES: f32 = 24.0;

/// The most lines of documentation a card shows.
const MAX_DOC_LINES: f32 = 14.0;

/// The most lines a card's signature takes.
const MAX_SIGNATURE_LINES: f32 = 3.0;

// ========================================================================
// Data Structures
// ========================================================================

/// The popup list of completion matches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompletionList {
    /// The cell the completed text starts at, the list opening under it.
    anchor: Rect,
    /// Where the rows were drawn last and the index of the first, for the
    /// pointer.
    drawn: Option<(Rect, usize)>,
    /// The match under the pointer, lit as a menu's rows are; `None` while
    /// the pointer is off the list.
    hovered: Option<usize>,
    /// The matches, in order.
    items: Vec<CompletionRow>,
    /// The most rows shown at once, as the app asked; `None` for
    /// [`MAX_ROWS`].
    rows: Option<usize>,
    /// The first row in sight.
    scroll: usize,
    /// The match lit, if any.
    selected: Option<usize>,
}

/// Where the parts of a [`CompletionList`]'s rows go, in pixels from the
/// left of their text.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Columns {
    /// Where the label starts, after the kind letters and their gap.
    label: f32,
    /// Where the details end, set against it.
    detail_end: f32,
    /// Where the sources start.
    source: f32,
    /// How wide the text of a row is.
    width: f32,
}

/// One match of a [`CompletionList`]: build one with
/// [`CompletionRow::new`] and the `with_` methods.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct CompletionRow {
    /// More about the match, dimmed at the row's right: a type, a source.
    detail: Option<String>,
    /// What the match is, shown in a card beside the list while it is
    /// selected, under its detail as a signature.
    documentation: Option<String>,
    /// A letter for its kind (`f` a function, `v` a variable), on a chip
    /// at the row's left.
    kind: Option<char>,
    /// The color of the kind letter and its chip's tint; the accent
    /// without one.
    kind_color: Option<TextColor>,
    /// The match as shown.
    label: String,
    /// The characters of the label the typed text matched, as char
    /// indices, marked in the match color.
    matches: Vec<usize>,
    /// Where the match came from (`lsp`, `words`), dimmed at the far right.
    source: Option<String>,
}

/// What became of an input offered to a [`CompletionList`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CompletionListResponse {
    /// The match at this index was clicked.
    Activated(usize),
    /// The input was the list's.
    Handled,
    /// The input was not the list's.
    Ignored,
}

// ========================================================================
// CompletionList Implementations
// ========================================================================

impl CompletionList {
    /// A list of `items` under `anchor`, the cell the completed text
    /// starts at, none of them lit.
    pub fn new(items: Vec<CompletionRow>, anchor: Rect) -> Self {
        Self {
            anchor,
            items,
            ..Self::default()
        }
    }

    /// This list showing `rows` matches at once (one at least), rather than
    /// ten; more scroll.
    pub fn with_rows(self, rows: usize) -> Self {
        Self {
            rows: Some(rows.max(1)),
            ..self
        }
    }

    /// The most rows shown at once.
    fn rows(&self) -> usize {
        self.rows.unwrap_or(MAX_ROWS)
    }

    /// Lights the match at `selected`, or none, scrolling to keep it in
    /// sight.
    pub fn set_selected(&mut self, selected: Option<usize>) {
        self.selected = selected.filter(|index| *index < self.items.len());
        if let Some(index) = self.selected {
            self.scroll = scroll_to_show(self.scroll, index, self.rows());
        }
    }

    /// Moves the list to open under `anchor`.
    pub fn set_anchor(&mut self, anchor: Rect) {
        self.anchor = anchor;
    }

    /// The match lit, if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Where the parts of a row go, each text as wide as `measure` says
    /// and the gaps [`label_space`] units of `space` pixels: the kind chips,
    /// `chip` pixels square, the labels and details up to their widest, and
    /// the sources at the right, none taking room when no match has one.
    /// The labels' column takes what the popup's least width leaves.
    fn columns(&self, space: f32, chip: f32, measure: &impl Fn(&str) -> f32) -> Columns {
        let widest = |texts: &mut dyn Iterator<Item = f32>| texts.reduce(f32::max);
        let kind = match self.items.iter().any(|item| item.kind.is_some()) {
            true => chip + KIND_GAP_SPACES * space,
            false => 0.0,
        };
        let label = widest(&mut self.items.iter().map(|item| measure(&item.label)))
            .map_or(0.0, |label| label.min(MAX_LABEL_SPACES * space));
        let gap = DETAIL_GAP_SPACES * space;
        let column = |texts: &mut dyn Iterator<Item = &str>, most: f32| {
            widest(&mut texts.map(measure)).map_or(0.0, |widest| gap + widest.min(most * space))
        };
        let details = &mut self.items.iter().filter_map(|item| item.detail.as_deref());
        let detail = column(details, MAX_DETAIL_SPACES);
        let sources = &mut self.items.iter().filter_map(|item| item.source.as_deref());
        let source = column(sources, MAX_SOURCE_SPACES);
        let width = (kind + label + detail + source)
            .max(MIN_WIDTH_SPACES * space)
            .ceil();
        let detail_end = width - source;
        Columns {
            detail_end,
            label: kind,
            source: detail_end + gap,
            width,
        }
    }

    /// The rows in sight: their indices.
    fn visible(&self) -> std::ops::Range<usize> {
        self.scroll..(self.scroll + self.rows()).min(self.items.len())
    }
    /// The match drawn under `point`, as last drawn; `None` off the list.
    fn row_at(&self, point: Point) -> Option<usize> {
        let (rows, first) = self.drawn?;
        if !rows.contains(point) {
            return None;
        }
        let count = self.visible().len().max(1);
        let row_height = rows.height / count as f32;
        let index = first + ((point.y - rows.y) / row_height) as usize;
        (index < self.items.len()).then_some(index)
    }
}

impl Widget for CompletionList {
    type Output = ();
    type Response = CompletionListResponse;

    /// Chooses the match clicked, and lights the match under the pointer;
    /// takes no other input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> CompletionListResponse {
        let hovered = match input {
            Input::PointerMoved(point) => Some(self.row_at(*point)),
            Input::PointerLeft => Some(None),
            _ => None,
        };
        if let Some(hovered) = hovered {
            if hovered != self.hovered {
                self.hovered = hovered;
                cx.request_redraw();
            }
            return match hovered {
                Some(_) => CompletionListResponse::Handled,
                None => CompletionListResponse::Ignored,
            };
        }
        let Input::PointerButton(button) = input else {
            return CompletionListResponse::Ignored;
        };
        let Some((rows, _)) = self.drawn else {
            return CompletionListResponse::Ignored;
        };
        if button.button != PointerButton::Left || !rows.contains(button.position) {
            return CompletionListResponse::Ignored;
        }
        if !button.pressed {
            return CompletionListResponse::Handled;
        }
        match self.row_at(button.position) {
            Some(index) => CompletionListResponse::Activated(index),
            None => CompletionListResponse::Handled,
        }
    }

    /// Draws the list in the overlay under its anchor, inside `area`.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let visible = self.visible();
        if visible.is_empty() {
            self.drawn = None;
            return;
        }
        let metrics = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        let shape = popup_shape(theme);
        let inset = Popup::inset(&shape, scale_factor);
        let space = label_space(frame, theme);
        let pad_x = space;
        let pad_y = (f32::from(shape.row_padding) * scale_factor as f32).round();
        let row_height = metrics.height + 2.0 * pad_y;
        let chip_side = (metrics.height * CHIP_SHARE).round();
        // Every text measured as it is drawn, in the label font.
        let columns = self.columns(space, chip_side, &|text| label_width(frame, theme, text));
        let width = columns.width + 2.0 * (pad_x + inset);
        let height = visible.len() as f32 * row_height + 2.0 * inset;
        let popup = Popup::placed(frame, self.anchor, (width, height), PopupSide::Below, area);
        let style = shape.floating_box(theme.raised, theme.border, scale_factor);
        let open = frame.overlay(|frame| frame.open_box(popup.rect(), &style));
        let content = popup.content(&shape, scale_factor);
        self.drawn = Some((content, visible.start));
        let (first, shown) = (visible.start, visible.len());
        for (row, index) in visible.enumerate() {
            let item = &self.items[index];
            let row_top = content.y + row as f32 * row_height;
            let top = row_top + pad_y;
            let text_left = content.x + pad_x;
            let is_selected = self.selected == Some(index);
            let state = Interaction {
                hover: f32::from(u8::from(self.hovered == Some(index))),
                selected: is_selected,
                ..Interaction::default()
            };
            frame.overlay(|frame| {
                let row_rect = Rect::new(content.x, row_top, content.width, row_height);
                let mut look = theme.look(Role::Item, state, frame.scale_factor());
                look.corner_radius = 0.0;
                frame.draw_look(row_rect, &look);
                let secondary_color = match is_selected {
                    true => ThemeToken::Foreground,
                    false => ThemeToken::Muted,
                };
                let clip = Rect::new(text_left, row_top, columns.width, row_height);
                if let Some(kind) = item.kind {
                    let color = item.kind_color.unwrap_or(ThemeToken::Accent.into());
                    let chip_top = (row_top + (row_height - chip_side) / 2.0).round();
                    let chip = Rect::new(text_left, chip_top, chip_side, chip_side);
                    draw_kind(frame, kind, color, (chip, top), theme);
                }
                let label = fuzzy::highlight(
                    &item.label,
                    &item.matches,
                    ThemeToken::Foreground.into(),
                    ThemeToken::MatchText.into(),
                )
                .with_ellipsis();
                let label = fit_label(frame, theme, &label, MAX_LABEL_SPACES * space);
                let at = Point::new(text_left + columns.label, top);
                draw_styled_label(frame, theme, &label, at, clip);
                // Each text cut to the room its column gives it, measured.
                let mut draw = |text: &str, color: ThemeToken, most: f32, x: Option<f32>| {
                    let styled = StyledText::plain(text, TextColor::Token(color)).with_ellipsis();
                    let cut = fit_label(frame, theme, &styled, most * space);
                    // A text with no start of its own is set against the
                    // details' end.
                    let x = x.unwrap_or_else(|| {
                        columns.detail_end - styled_label_width(frame, theme, &cut)
                    });
                    draw_styled_label(frame, theme, &cut, Point::new(text_left + x, top), clip);
                };
                if let Some(detail) = &item.detail {
                    draw(detail, secondary_color, MAX_DETAIL_SPACES, None);
                }
                if let Some(source) = &item.source {
                    draw(
                        source,
                        secondary_color,
                        MAX_SOURCE_SPACES,
                        Some(columns.source),
                    );
                }
            });
        }
        if self.items.len() > shown {
            frame
                .overlay(|frame| draw_thumb(frame, content, first, shown, self.items.len(), theme));
        }
        frame.close_box(open);
        let selected = self.selected.and_then(|index| self.items.get(index));
        if let Some(documentation) = selected.and_then(Documentation::of) {
            // The card keeps clear of the text being completed as of the list.
            let list = popup.rect();
            let top = list.y.min(self.anchor.y);
            let bottom = (list.y + list.height).max(self.anchor.y + self.anchor.height);
            let clear = Rect::new(list.x, top, list.width, bottom - top);
            documentation.draw(frame, clear, (&shape, space), theme);
        }
    }
}

/// What a documentation card shows for the selected match.
struct Documentation<'a> {
    /// The documentation itself.
    text: &'a str,
    /// The match's detail, over a line, as its signature.
    signature: Option<&'a str>,
    /// Where the match came from, under the documentation.
    source: Option<&'a str>,
}

impl<'a> Documentation<'a> {
    /// The card for `row`, or `None` when it has no documentation.
    fn of(row: &'a CompletionRow) -> Option<Self> {
        let text = row.documentation.as_deref().map(str::trim)?;
        (!text.is_empty()).then(|| Self {
            signature: row
                .detail
                .as_deref()
                .map(str::trim)
                .filter(|it| !it.is_empty()),
            source: row.source.as_deref(),
            text,
        })
    }

    /// Draws the card by `list` (the popup's box and the text it
    /// completes), never over it, in a box of `shape` with paddings in
    /// [`label_space`] units of `space` pixels: nothing when there is no
    /// room for a line of it.
    fn draw(&self, frame: &mut Frame, list: Rect, (shape, space): (&Shape, f32), theme: &Theme) {
        let scale_factor = frame.scale_factor();
        let line = frame.ui_line_height();
        let inset = Popup::inset(shape, scale_factor);
        let padding = space.round();
        let frame_width = 2.0 * (padding + inset);
        let paragraph = Paragraph::plain(self.text, ThemeToken::Foreground.into());
        let signature = self
            .signature
            .map(|signature| Paragraph::plain(signature, ThemeToken::Foreground.into()));
        let source = self.source.map(|source| {
            let source = StyledText::plain(source, ThemeToken::Muted.into()).with_ellipsis();
            fit_label(frame, theme, &source, MAX_DOC_SPACES * space)
        });
        let wanted = MAX_DOC_SPACES * space + frame_width;
        let narrowest = MIN_DOC_SPACES * space + frame_width;
        let bounds = frame.bounds();
        let (beside, width) = card_width(list, bounds, wanted, narrowest);
        let text_width = width - frame_width;
        // The signature takes at most a few lines, and a gap with the line
        // in it.
        let heading = signature.as_ref().map_or(0.0, |signature| {
            let height = frame.measure_paragraph(signature, text_width);
            height.min(MAX_SIGNATURE_LINES * line) + line
        });
        let text_height = frame
            .measure_paragraph(&paragraph, text_width)
            .min(MAX_DOC_LINES * line);
        let footer = match source {
            Some(_) => line * 1.5,
            None => 0.0,
        };
        let edge = 2.0 * (padding / 2.0 + inset);
        let rect = card_rect(
            list,
            bounds,
            width,
            heading + text_height + footer + edge,
            beside,
        );
        let text_height = text_height.min(rect.height - heading - footer - edge);
        if text_height < line {
            return;
        }
        let style = shape.floating_box(theme.raised, theme.border, scale_factor);
        let open = frame.overlay(|frame| frame.open_box(rect, &style));
        let content = Popup::with_rect(rect).content(shape, scale_factor);
        let top = content.y + padding / 2.0;
        let text = Rect::new(content.x + padding, top + heading, text_width, text_height);
        frame.overlay(|frame| {
            if let Some(signature) = &signature {
                let room = Rect::new(text.x, top, text_width, heading - line);
                frame.clipped(room, |frame| {
                    frame.draw_paragraph(signature, room, theme);
                });
                let stroke = (scale_factor as f32).round().max(1.0);
                let y = (top + heading - line / 2.0).round();
                let rule = Rect::new(content.x, y, content.width, stroke);
                frame.fill_rect_over_text(rule, theme.border);
            }
            frame.clipped(text, |frame| {
                frame.draw_paragraph(&paragraph, text, theme);
            });
            if let Some(source) = &source {
                let y = text.y + text_height + line / 2.0;
                draw_styled_label(frame, theme, source, Point::new(text.x, y), content);
            }
        });
        frame.close_box(open);
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Draws `kind` in `color` on a chip at `chip`, tinted with that color, on
/// the row's line of text from `top`.
fn draw_kind(
    frame: &mut Frame,
    kind: char,
    color: TextColor,
    (chip, top): (Rect, f32),
    theme: &Theme,
) {
    let style = BoxStyle {
        border: None,
        corner_radius: f32::from(theme.shape.control_radius.min(CHIP_CORNER_RADIUS))
            * frame.scale_factor() as f32,
        fill: Rgba::from(theme.raised.mix(color.resolve(theme), CHIP_TINT)),
        shadow: None,
    };
    frame.draw_box(chip, &style);
    let letter = StyledText::from(Span::new(kind.to_string(), color).bold());
    let width = styled_label_width(frame, theme, &letter);
    let at = Point::new((chip.x + (chip.width - width) / 2.0).round(), top);
    // The chip's column: the letter's line may stand taller than the chip.
    let bounds = frame.bounds();
    let clip = Rect::new(chip.x, bounds.y, chip.width, bounds.height);
    draw_styled_label(frame, theme, &letter, at, clip);
}

/// Draws the scroll thumb at the right of `content`: as tall a share of it
/// as `shown` rows are of `count` matches, as far down as `first` is.
fn draw_thumb(
    frame: &mut Frame,
    content: Rect,
    first: usize,
    shown: usize,
    count: usize,
    theme: &Theme,
) {
    let width = (THUMB_WIDTH * frame.scale_factor() as f32).round().max(1.0);
    let (height, top) = thumb_span(content.height, first, shown, count);
    let thumb = Rect::new(
        content.x + content.width - width,
        content.y + top,
        width,
        height,
    );
    let style = BoxStyle {
        border: None,
        corner_radius: width / 2.0,
        fill: Rgba::from(theme.muted),
        shadow: None,
    };
    frame.draw_box(thumb, &style);
}

/// How tall the scroll thumb is down a track `track` pixels tall, and how
/// far down it, when `shown` of `count` matches show from `first`: never
/// shorter than a sixth of the track, so it stays easy to see.
fn thumb_span(track: f32, first: usize, shown: usize, count: usize) -> (f32, f32) {
    let count = count.max(1) as f32;
    let height = (track * shown as f32 / count).max(track / 6.0).min(track);
    let hidden = (count - shown as f32).max(1.0);
    let top = (track - height) * first as f32 / hidden;
    (height.round(), top.round())
}

/// Whether a documentation card `wanted` pixels wide goes beside `list`,
/// the popup's box, inside `bounds`, and how wide it is: beside it,
/// narrowed to the room on the roomier side down to `narrowest`, when a
/// side has that room; else at the width it wants, cut to `bounds`.
fn card_width(list: Rect, bounds: Rect, wanted: f32, narrowest: f32) -> (bool, f32) {
    let right = bounds.x + bounds.width - (list.x + list.width);
    let left = list.x - bounds.x;
    let room = right.max(left);
    match room >= wanted.min(narrowest) {
        true => (true, wanted.min(room)),
        false => (false, wanted.min(bounds.width)),
    }
}

/// Where a documentation card `width` by `height` goes by `list` inside
/// `bounds`, never over the list: `beside` it, on the right where it fits
/// and else on the left, its top at the list's as far as `bounds` allows;
/// otherwise under it or over it, whichever has more room, cut to that
/// room.
fn card_rect(list: Rect, bounds: Rect, width: f32, height: f32, beside: bool) -> Rect {
    let bottom = bounds.y + bounds.height;
    let right = bounds.x + bounds.width;
    if beside {
        let x = match list.x + list.width + width <= right {
            true => list.x + list.width,
            false => list.x - width,
        };
        let height = height.min(bounds.height);
        let y = list.y.min(bottom - height).max(bounds.y);
        return Rect::new(x, y, width, height);
    }
    let x = list.x.min(right - width).max(bounds.x);
    let below = bottom - (list.y + list.height);
    let above = list.y - bounds.y;
    match below >= above {
        true => Rect::new(x, list.y + list.height, width, height.min(below)),
        false => {
            let height = height.min(above);
            Rect::new(x, list.y - height, width, height)
        }
    }
}

/// Crisp popup shape derived from `theme`: tighter corners, compact rows, and
/// full-width row bands while preserving square grid themes.
fn popup_shape(theme: &Theme) -> Shape {
    Shape {
        corner_radius: theme.shape.corner_radius.min(POPUP_CORNER_RADIUS),
        highlight_inset: 0,
        row_padding: theme.shape.code_row_padding(),
        ..theme.shape
    }
}

// ========================================================================
// CompletionRow Implementations
// ========================================================================

impl CompletionRow {
    /// A match shown as `label`, with no kind, detail, or source.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            detail: None,
            documentation: None,
            kind: None,
            kind_color: None,
            label: label.into(),
            matches: Vec::new(),
            source: None,
        }
    }

    /// The same match with `detail` dimmed at the row's right: a type, a
    /// signature.
    pub fn with_detail(self, detail: impl Into<String>) -> Self {
        Self {
            detail: Some(detail.into()),
            ..self
        }
    }

    /// The same match with `documentation`, shown in a card beside the
    /// list while it is selected, its detail over it as a signature and its
    /// source under it.
    pub fn with_documentation(self, documentation: impl Into<String>) -> Self {
        Self {
            documentation: Some(documentation.into()),
            ..self
        }
    }

    /// The same match with `kind` (`f` a function, `v` a variable) on a
    /// chip at the row's left, in the accent color unless
    /// [`CompletionRow::with_kind_color`] gives one.
    pub fn with_kind(self, kind: char) -> Self {
        Self {
            kind: Some(kind),
            ..self
        }
    }

    /// The same match with its kind letter in `color` and its chip tinted
    /// with it: a palette color, so a theme change recolors it.
    pub fn with_kind_color(self, color: TextColor) -> Self {
        Self {
            kind_color: Some(color),
            ..self
        }
    }

    /// The same match with the characters of its label at `positions`
    /// (char indices, as [`FuzzyMatch::positions`](crate::FuzzyMatch)
    /// holds them) marked in the match color: what the typed text matched.
    pub fn with_matches(self, positions: impl IntoIterator<Item = usize>) -> Self {
        Self {
            matches: positions.into_iter().collect(),
            ..self
        }
    }

    /// The same match naming where it came from (`lsp`, `words`), dimmed
    /// at the far right.
    pub fn with_source(self, source: impl Into<String>) -> Self {
        Self {
            source: Some(source.into()),
            ..self
        }
    }
}

// ========================================================================
// CompletionListResponse Implementations
// ========================================================================

impl Response for CompletionListResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn row(label: &str, detail: Option<&str>) -> CompletionRow {
        let row = CompletionRow::new(label).with_kind('f');
        match detail {
            Some(detail) => row.with_detail(detail),
            None => row,
        }
    }

    /// The columns of a list of `rows`, each character a pixel wide and
    /// the space a pixel.
    fn columns(rows: &[CompletionRow]) -> Columns {
        let list = CompletionList::new(rows.to_vec(), Rect::default());
        list.columns(1.0, 1.0, &|text: &str| text.chars().count() as f32)
    }

    #[test]
    fn test_a_source_column_follows_the_details_when_any_match_names_one() {
        let mut items = vec![
            row("calculate_completion_width", Some("usize")),
            row("beta", None),
        ];
        let without = columns(&items);
        items[1] = items[1].clone().with_source("words");
        let with = columns(&items);
        assert_eq!(
            with.width,
            without.width + DETAIL_GAP_SPACES + 5.0,
            "a gap and `words`"
        );
        assert_eq!(
            with.source,
            without.width + DETAIL_GAP_SPACES,
            "after the details"
        );
    }

    #[test]
    fn test_short_matches_respect_the_minimum_width() {
        let columns = columns(&[row("if", None), row("in", None)]);
        assert_eq!(columns.width, MIN_WIDTH_SPACES);
    }

    #[test]
    fn test_the_selection_scrolls_into_sight_both_ways() {
        let items = (0..25).map(|n| row(&n.to_string(), None)).collect();
        let mut list = CompletionList::new(items, Rect::default());
        list.set_selected(Some(14));
        assert_eq!(list.visible(), 5..15, "the selected one last");
        list.set_selected(Some(2));
        assert_eq!(list.visible(), 2..12, "the selected one first");
        list.set_selected(Some(99));
        assert_eq!(list.selected(), None, "past the end lights none");
    }

    #[test]
    fn test_the_app_sets_how_many_rows_show_at_once() {
        let items = (0..25).map(|n| row(&n.to_string(), None)).collect();
        let mut list = CompletionList::new(items, Rect::default()).with_rows(4);
        assert_eq!(list.visible(), 0..4);
        list.set_selected(Some(9));
        assert_eq!(list.visible(), 6..10, "scrolled by its own rows");
    }

    #[test]
    fn test_the_list_opens_under_its_anchor_with_the_selected_row_lit() {
        let theme = Theme::dark();
        let mut list = CompletionList::new(
            vec![row("alpha", None), row("beta", Some("u8"))],
            Rect::new(10.0, 10.0, 8.0, 16.0),
        );
        list.set_selected(Some(1));
        let Some(snapshot) = crate::app::offscreen::render(300, 200, |frame| {
            frame.clear(crate::base::color::Rgba::from(theme.background));
            list.draw(frame, frame.bounds(), &theme);
        }) else {
            return;
        };
        let (content, first) = list.drawn.expect("drawn");
        assert_eq!(first, 0);
        assert!(content.y >= 26.0, "under the anchor: {content:?}");
        let metrics = snapshot.metrics();
        let shape = popup_shape(&theme);
        let row_height = metrics.height + 2.0 * f32::from(shape.row_padding);
        let second = content.y + row_height + 2.0;
        snapshot.assert_pixel(
            content.x + content.width / 2.0,
            second,
            theme.selected_row,
            "lit with selected row fill",
        );
        snapshot.assert_pixel(
            content.x + content.width - 1.0,
            content.y + 1.0,
            theme.raised,
            "not lit",
        );
    }

    #[test]
    fn test_the_selected_match_s_documentation_shows_in_a_card_beside_the_list() {
        let theme = Theme::dark();
        let documented = row("alpha", Some("fn alpha()")).with_documentation("Does alpha.");
        let mut list = CompletionList::new(
            vec![documented, row("beta", None)],
            Rect::new(10.0, 10.0, 8.0, 16.0),
        );
        let mut beside = |selected: usize| {
            list.set_selected(Some(selected));
            let snapshot = crate::app::offscreen::render(800, 300, |frame| {
                frame.clear(crate::base::color::Rgba::from(theme.background));
                list.draw(frame, frame.bounds(), &theme);
            })?;
            let (content, _) = list.drawn.expect("drawn");
            // Past the list's right edge and its shadow, under the card's top.
            Some(snapshot.pixel(content.x + content.width + 40.0, content.y + 4.0))
        };
        let Some(with_card) = beside(0) else {
            return;
        };
        assert_eq!(with_card, theme.raised, "the card beside the list");
        assert_eq!(
            beside(1),
            Some(theme.background),
            "no card for a match without documentation"
        );
    }

    #[test]
    fn test_a_kind_chip_is_tinted_with_its_color() {
        let theme = Theme::dark();
        let color = TextColor::Token(ThemeToken::Danger);
        let mut list = CompletionList::new(
            vec![
                CompletionRow::new("alpha")
                    .with_kind('f')
                    .with_kind_color(color),
            ],
            Rect::new(10.0, 10.0, 8.0, 16.0),
        );
        let Some(snapshot) = crate::app::offscreen::render(300, 200, |frame| {
            frame.clear(crate::base::color::Rgba::from(theme.background));
            list.draw(frame, frame.bounds(), &theme);
        }) else {
            return;
        };
        let (content, _) = list.drawn.expect("drawn");
        let space = snapshot.metrics().width;
        let side = (snapshot.metrics().height * CHIP_SHARE).round();
        let row_height =
            snapshot.metrics().height + 2.0 * f32::from(popup_shape(&theme).row_padding);
        let chip_top = (content.y + (row_height - side) / 2.0).round();
        let tint = theme.raised.mix(color.resolve(&theme), CHIP_TINT);
        snapshot.assert_pixel(
            content.x + space.round() + 2.0,
            chip_top + side - 3.0,
            tint,
            "the chip's fill",
        );
    }

    #[test]
    fn test_the_thumb_is_as_tall_as_the_share_shown_and_as_far_down_as_the_list() {
        assert_eq!(thumb_span(100.0, 0, 10, 20), (50.0, 0.0), "the top half");
        assert_eq!(thumb_span(100.0, 10, 10, 20), (50.0, 50.0), "at the end");
        assert_eq!(
            thumb_span(120.0, 0, 10, 1000),
            (20.0, 0.0),
            "never shorter than a sixth of the track"
        );
    }

    #[test]
    fn test_a_documentation_card_goes_beside_the_list_with_room_else_under_it() {
        let bounds = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let at = |x: f32| Rect::new(x, 100.0, 200.0, 150.0);
        assert_eq!(card_width(at(100.0), bounds, 400.0, 150.0), (true, 400.0));
        assert_eq!(
            card_width(at(350.0), bounds, 600.0, 150.0),
            (true, 450.0),
            "narrowed to the roomier side"
        );
        let narrow = Rect::new(0.0, 0.0, 500.0, 600.0);
        assert_eq!(card_width(at(150.0), narrow, 400.0, 200.0), (false, 400.0));
        assert_eq!(
            card_rect(at(500.0), bounds, 400.0, 300.0, true),
            Rect::new(100.0, 100.0, 400.0, 300.0),
            "on the left where only there it fits"
        );
        assert_eq!(
            card_rect(at(100.0), bounds, 400.0, 560.0, true),
            Rect::new(300.0, 40.0, 400.0, 560.0),
            "lifted to stay inside the window"
        );
        let low = Rect::new(100.0, 400.0, 200.0, 150.0);
        assert_eq!(
            card_rect(low, narrow, 400.0, 500.0, false),
            Rect::new(100.0, 0.0, 400.0, 400.0),
            "over the list, the roomier way, cut to the room"
        );
    }

    #[test]
    fn test_the_width_holds_the_widest_label_and_detail() {
        let label = "calculate_completion_width";
        let detail = "usize";
        let columns = columns(&[row(label, Some(detail)), row("lines", None)]);
        // The kind letter and its gap, the label, a gap, and the detail.
        let kind = 1.0 + KIND_GAP_SPACES;
        assert_eq!(columns.label, kind);
        let width = kind + label.len() as f32 + DETAIL_GAP_SPACES + detail.len() as f32;
        assert_eq!(columns.width, width);
        assert_eq!(columns.detail_end, width, "details end at the right");
    }

    #[test]
    fn test_with_no_kind_letters_the_labels_start_at_the_left() {
        let rows = [CompletionRow::new("alpha"), CompletionRow::new("beta")];
        assert_eq!(columns(&rows).label, 0.0);
    }

    #[test]
    fn test_a_long_label_takes_no_more_than_its_cap() {
        let long = "x".repeat(100);
        let columns = columns(&[CompletionRow::new(long)]);
        assert_eq!(columns.width, MAX_LABEL_SPACES);
    }
}
