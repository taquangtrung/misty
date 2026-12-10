//! [`CompletionList`]: the popup of matches an editor offers while the user
//! types, under the cell the completed text starts at (above it when there
//! is no room below), each row a match's kind letter, its label, its
//! detail, and the source it came from, dimmed at the right, the selected
//! match lit. Its words are in the frame's label font
//! ([`Frame::label_font`]); an editor offering code draws it inside
//! [`Frame::with_label_font`] for the cell grid.
//!
//! The list shows what the app gives it and the match the app selects (an
//! editor's own completion keys move the selection), scrolling to keep the
//! selected one in sight, at most [`MAX_ROWS`] rows at a time. A click on a
//! row chooses that match, which [`Widget::handle`] returns.
//!
//! Use a `CompletionList` for matches offered while the user types: it
//! sizes itself to them and hangs from the text they complete. For a list
//! the app lays over its own view, on its cell grid, with rows that nest
//! and fold (an outline), use a [`DropList`](crate::widgets::DropList).

use super::super::app::context::EventCx;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::geometry::{Point, Rect};
use super::super::base::list::scroll_to_show;
use super::super::base::look::{Interaction, Role};
use super::super::base::styled::{StyledText, TextColor};
use super::super::base::theme::{Shape, Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::label::{draw_styled_label, fit_label, label_space, label_width, styled_label_width};
use super::popup::{Popup, PopupSide};

// ========================================================================
// Constants
// ========================================================================

/// The narrowest the popup's text is drawn, in [`label_space`] units, so
/// short matches sit in a readable box.
const MIN_WIDTH_SPACES: f32 = 28.0;

/// The most rows shown at once; more scroll.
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
const POPUP_CORNER_RADIUS: u16 = 2;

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
    /// A letter for its kind (`f` a function, `v` a variable), in the
    /// accent color at the row's left.
    kind: Option<char>,
    /// The match as shown.
    label: String,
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

    /// Lights the match at `selected`, or none, scrolling to keep it in
    /// sight.
    pub fn set_selected(&mut self, selected: Option<usize>) {
        self.selected = selected.filter(|index| *index < self.items.len());
        if let Some(index) = self.selected {
            self.scroll = scroll_to_show(self.scroll, index, MAX_ROWS);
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
    /// and the gaps [`label_space`] units of `space` pixels: the kind
    /// letters, the labels and details up to their widest, and the sources
    /// at the right, none taking room when no match has one. The labels'
    /// column takes what the popup's least width leaves.
    fn columns(&self, space: f32, measure: &impl Fn(&str) -> f32) -> Columns {
        let widest = |texts: &mut dyn Iterator<Item = f32>| texts.reduce(f32::max);
        let kinds = &mut self.items.iter().filter_map(|item| item.kind);
        let kind = widest(&mut kinds.map(|kind| measure(&kind.to_string())))
            .map_or(0.0, |kind| kind + KIND_GAP_SPACES * space);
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
        self.scroll..(self.scroll + MAX_ROWS).min(self.items.len())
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
        // Every text measured as it is drawn, in the label font.
        let columns = self.columns(space, &|text| label_width(frame, theme, text));
        let width = columns.width + 2.0 * (pad_x + inset);
        let height = visible.len() as f32 * row_height + 2.0 * inset;
        let popup = Popup::new(self.anchor, width, height, PopupSide::Below, area);
        let style = shape.floating_box(theme.raised, theme.border, scale_factor);
        frame.overlay(|frame| frame.draw_box(popup.rect(), &style));
        let content = popup.content(&shape, scale_factor);
        self.drawn = Some((content, visible.start));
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
                let (kind_color, secondary_color) = match is_selected {
                    true => (ThemeToken::Foreground, ThemeToken::Foreground),
                    false => (ThemeToken::Accent, ThemeToken::Muted),
                };
                let clip = Rect::new(text_left, row_top, columns.width, row_height);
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
                if let Some(kind) = item.kind {
                    draw(&kind.to_string(), kind_color, MAX_LABEL_SPACES, Some(0.0));
                }
                draw(
                    &item.label,
                    ThemeToken::Foreground,
                    MAX_LABEL_SPACES,
                    Some(columns.label),
                );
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
    }
}

// ========================================================================
// Functions
// ========================================================================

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
            kind: None,
            label: label.into(),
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

    /// The same match with `kind` (`f` a function, `v` a variable) in the
    /// accent color at the row's left.
    pub fn with_kind(self, kind: char) -> Self {
        Self {
            kind: Some(kind),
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
        list.columns(1.0, &|text: &str| text.chars().count() as f32)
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
