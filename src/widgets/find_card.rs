//! [`FindCard`]: the small card a search is typed on, hung from the top
//! right corner of the area being searched, as an editor's find box is: a
//! label naming the search (its direction, `/` or `?`), the query in a well
//! with its caret, and how many matches it found, if the app says.
//!
//! The app keeps the query and its caret, edited with its own keys, and
//! tells the card what to show before each draw
//! ([`FindCard::set_query`]); the card lays the query out in the label
//! font, scrolled so the caret stays in the well. It takes the pointer
//! only to keep a click on it from reaching what is under it.

use accesskit::{Node, Role};

use super::super::app::context::EventCx;
use super::super::app::control::MeasureCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::box_style::BoxStyle;
use super::super::base::color::Rgba;
use super::super::base::geometry::{Point, Rect};
use super::super::base::styled::{Span, StyledText, TextColor};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::Input;
use super::super::render::icon::logical;
use super::super::render::layout::{Extent, Length, TextUnit};
use super::label::{draw_styled_label, styled_label_width};
use super::popup::{Popup, PopupSide};

// ========================================================================
// Constants
// ========================================================================

/// How wide the card is unless told otherwise ([`FindCard::with_width`]),
/// in [`label_space`](super::label::label_space) units, and the least it
/// shrinks to in a narrow area before the area clips it instead.
const WIDTH_SPACES: f32 = 34.0;
const MIN_WIDTH_SPACES: f32 = 14.0;

/// How far in from the area's top and right edges the card hangs, in
/// logical pixels.
const EDGE_GAP: f32 = 6.0;

/// The room around the card's contents, and between its parts, in
/// [`label_space`](super::label::label_space) units.
const PAD_SPACES: f32 = 0.6;
const GAP_SPACES: f32 = 0.5;

/// How far the query sits in from the well's left edge, in logical pixels.
const WELL_INSET: f32 = 4.0;

/// How wide the caret is, in logical pixels.
const CARET_WIDTH: f32 = 1.0;

// ========================================================================
// Data Structures
// ========================================================================

/// The find card of an area being searched. The app owns it and tells it
/// the query before each draw.
#[derive(Clone, Debug, Default)]
pub struct FindCard {
    /// How many characters of the query sit before the caret.
    caret: usize,
    /// Whether the caret is in its shown phase, as the app blinks it.
    caret_shown: bool,
    /// How many matches the search found, as the app words it, if it says.
    count: Option<String>,
    /// Where the card was drawn last, or `None` before it was.
    drawn: Option<Rect>,
    /// What names the search: its direction, `/` or `?`.
    label: String,
    /// What has been typed.
    query: String,
    /// How wide it is, as the app asked; `None` for [`WIDTH_SPACES`] text
    /// units.
    width: Option<Extent>,
}

/// What became of an input offered to a [`FindCard`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FindCardResponse {
    /// A press landed on the card: nothing under it should take it.
    Handled,
    /// The input was not the card's.
    Ignored,
}

// ========================================================================
// FindCard Implementations
// ========================================================================

impl FindCard {
    /// A card naming its search `label`, nothing typed yet.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }

    /// This card `width` wide, rather than 34 text units: narrower only
    /// where the area is, down to a least width. [`Extent::Fraction`] is a
    /// share of the area being searched; [`Extent::Auto`] spans it.
    pub fn with_width(self, width: Extent) -> Self {
        Self {
            width: Some(width),
            ..self
        }
    }

    /// Shows `query` with the caret `caret` characters into it, drawn
    /// while `caret_shown`, under the label `label`.
    pub fn set_query(&mut self, label: &str, query: &str, caret: usize, caret_shown: bool) {
        if self.label != label {
            label.clone_into(&mut self.label);
        }
        if self.query != query {
            query.clone_into(&mut self.query);
        }
        self.caret = caret.min(query.chars().count());
        self.caret_shown = caret_shown;
    }

    /// Shows `count`, how many matches the search found, at the card's
    /// right, or nothing for `None`.
    pub fn set_count(&mut self, count: Option<&str>) {
        self.count = count.map(str::to_owned);
    }

    /// Where the card was drawn last, or `None` before it was.
    pub fn rect(&self) -> Option<Rect> {
        self.drawn
    }

    /// Describes the card as last drawn to screen readers as `id`: a search
    /// box named by its label and the count, holding the query. Nothing
    /// before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(rect) = self.drawn else {
            return;
        };
        let mut node = Node::new(Role::SearchInput);
        let label = match &self.count {
            Some(count) => format!("{} {count}", self.label),
            None => self.label.clone(),
        };
        node.set_label(label);
        node.set_value(self.query.as_str());
        frame.access(id, rect, node);
    }

    /// Whether `point` is on the card as last drawn.
    pub fn contains(&self, point: Point) -> bool {
        self.drawn.is_some_and(|rect| rect.contains(point))
    }
}

impl Widget for FindCard {
    type Output = ();
    type Response = FindCardResponse;

    /// Takes a press on the card, so it does not reach what is under it.
    fn handle(&mut self, input: &Input, _cx: &mut EventCx<'_>) -> FindCardResponse {
        match input {
            Input::PointerButton(button) if button.pressed && self.contains(button.position) => {
                FindCardResponse::Handled
            }
            _ => FindCardResponse::Ignored,
        }
    }

    /// Draws the card hung from the top right corner of `area`, the area
    /// being searched.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let scale_factor = frame.scale_factor();
        let cx = MeasureCx::new(frame, theme);
        let (line, space) = (cx.label_line, cx.label_space);
        let gap = logical(EDGE_GAP, scale_factor);
        let pad = (PAD_SPACES * space).round();
        let inset = Popup::inset(&theme.shape, scale_factor);
        let room = (area.width - 2.0 * gap).max(MIN_WIDTH_SPACES * space);
        let unit = TextUnit {
            across: space,
            down: line,
        };
        let asked = self.width.unwrap_or(Extent::Text(WIDTH_SPACES));
        let asked = match asked.length(true, unit, scale_factor) {
            Length::Fixed(pixels) => pixels,
            Length::Percent(share) => share * area.width,
            Length::Auto | Length::Flex(_) => room,
        };
        let width = asked.min(room).max(MIN_WIDTH_SPACES * space).floor();
        let height = (line + 2.0 * (pad + inset)).ceil();
        let anchor = Rect::new(area.x + area.width - gap - width, area.y + gap, width, 0.0);
        let popup = Popup::new(anchor, width, height, PopupSide::Below, frame.bounds());
        let open = popup.open(frame, theme);
        self.drawn = Some(popup.rect());
        let content = popup.content(&theme.shape, scale_factor);
        let top = content.y + pad;
        let part_gap = (GAP_SPACES * space).round();
        let label = StyledText::from(
            Span::new(self.label.as_str(), TextColor::Token(ThemeToken::Muted)).bold(),
        );
        let label_x = content.x + pad;
        let field_x = label_x + styled_label_width(frame, theme, &label).ceil() + part_gap;
        let count = self
            .count
            .as_deref()
            .map(|count| StyledText::plain(count, TextColor::Token(ThemeToken::Muted)));
        let count_width = count.as_ref().map_or(0.0, |count| {
            styled_label_width(frame, theme, count).ceil() + part_gap
        });
        let right = content.x + content.width - pad;
        let field = Rect::new(
            field_x,
            top,
            (right - count_width - field_x).max(space),
            line,
        );
        let well_inset = logical(WELL_INSET, scale_factor);
        let room = (field.width - 2.0 * well_inset).max(0.0);
        // The query scrolled left as far as keeps the caret in the well.
        let before: String = self.query.chars().take(self.caret).collect();
        let caret_at = styled_label_width(frame, theme, &plain(&before));
        let scroll = (caret_at - room + logical(CARET_WIDTH, scale_factor)).max(0.0);
        let text_x = field.x + well_inset - scroll;
        let well = BoxStyle {
            border: None,
            corner_radius: f32::from(theme.shape.control_radius) * scale_factor as f32,
            fill: Rgba::from(theme.background),
            shadow: None,
        };
        let clip = Rect::new(field.x + well_inset, field.y, room, field.height);
        frame.overlay(|frame| {
            draw_styled_label(frame, theme, &label, Point::new(label_x, top), content);
            frame.draw_box(field, &well);
            draw_styled_label(
                frame,
                theme,
                &plain(&self.query),
                Point::new(text_x, top),
                clip,
            );
            if self.caret_shown {
                let caret = Rect::new(
                    (text_x + caret_at).round(),
                    top,
                    logical(CARET_WIDTH, scale_factor),
                    line,
                );
                frame.fill_rect_over_text(caret, theme.cursor);
            }
            if let Some(count) = &count {
                let at = Point::new(right - count_width + part_gap, top);
                draw_styled_label(frame, theme, count, at, content);
            }
        });
        frame.close_box(open);
    }
}

impl Response for FindCardResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `text` in the foreground color.
fn plain(text: &str) -> StyledText {
    StyledText::plain(text, TextColor::Token(ThemeToken::Foreground))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;
    use crate::input::event::{ButtonInput, PointerButton};
    use crate::testing::{TestWindow, drawn_text};
    use crate::widgets::label_space;

    /// The card over an 800 by 600 area showing `query`, the caret at its
    /// end, and where its text segments landed.
    fn drawn(query: &str) -> (FindCard, Frame) {
        let mut card = FindCard::new("/");
        card.set_query("/", query, query.chars().count(), true);
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        card.draw(&mut frame, bounds, &Theme::dark());
        (card, frame)
    }

    #[test]
    fn test_the_card_hangs_from_the_area_s_top_right_corner() {
        let (card, frame) = drawn("needle");
        let rect = card.rect().expect("drawn");
        assert!(
            rect.x + rect.width <= 800.0 && rect.x + rect.width >= 780.0,
            "{rect:?}"
        );
        assert!(rect.y <= 20.0, "{rect:?}");
        let text = drawn_text(&frame);
        assert!(text.iter().any(|shown| shown == "needle"), "{text:?}");
        assert!(text.iter().any(|shown| shown == "/"), "{text:?}");
    }

    #[test]
    fn test_the_card_is_as_wide_as_the_app_asks_down_to_its_least() {
        let theme = Theme::dark();
        let width = |card: FindCard| {
            let mut card = card;
            let mut frame = offscreen::plain_frame(800, 600);
            let bounds = frame.bounds();
            card.draw(&mut frame, bounds, &theme);
            card.rect().expect("drawn").width
        };
        let space = label_space(&offscreen::plain_frame(800, 600), &theme);
        let inset = 2.0 * space;
        let default = width(FindCard::new("/"));
        let wide = width(FindCard::new("/").with_width(Extent::Text(60.0)));
        assert!(wide > default + 20.0 * space, "{wide} past {default}");
        let tiny = width(FindCard::new("/").with_width(Extent::Hairline));
        assert!(
            tiny >= MIN_WIDTH_SPACES * space - inset,
            "{tiny}: its least"
        );
    }

    #[test]
    fn test_a_long_query_scrolls_so_its_caret_stays_in_the_well() {
        let (card, frame) = drawn(&"x".repeat(200));
        let rect = card.rect().expect("drawn");
        let caret = frame
            .overlay
            .quads()
            .find(|quad| quad.color == Rgba::from(Theme::dark().cursor))
            .map(|quad| quad.rect)
            .expect("the caret");
        assert!(
            rect.contains(Point::new(caret.x, caret.y)),
            "{caret:?} in {rect:?}"
        );
    }

    #[test]
    fn test_a_count_shows_and_a_press_on_the_card_is_its_own() {
        let mut card = FindCard::new("/");
        card.set_query("/", "a", 1, false);
        card.set_count(Some("3 of 12"));
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        card.draw(&mut frame, bounds, &Theme::dark());
        assert!(drawn_text(&frame).iter().any(|shown| shown == "3 of 12"));
        let rect = card.rect().expect("drawn");
        let mut window = TestWindow::new(800, 600);
        let on = Input::PointerButton(ButtonInput::press(
            PointerButton::Left,
            Point::new(rect.x + 2.0, rect.y + 2.0),
        ));
        assert_eq!(window.feed(&mut card, &on), FindCardResponse::Handled);
        let off = Input::PointerButton(ButtonInput::press(
            PointerButton::Left,
            Point::new(5.0, 500.0),
        ));
        assert_eq!(window.feed(&mut card, &off), FindCardResponse::Ignored);
    }

    #[test]
    fn test_screen_readers_hear_a_search_box_holding_the_query() {
        let (card, mut frame) = drawn("needle");
        card.access(&mut frame, FocusId::new("find"));
        let text = crate::testing::ui_text(&frame, "t");
        assert!(text.contains("needle"), "{text}");
    }
}
