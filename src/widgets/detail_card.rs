//! [`DetailCard`]: a card of details an app hangs by the thing they are
//! about, as an inspector does: lines across the card, sections under
//! headings, and labels with their values beside them in one column, a
//! color's value with a swatch of it.
//!
//! The card is as wide whatever it says, and [`DetailCard::with_section_lines`]
//! keeps its height too, so it holds still while what it is about changes
//! from one moment to the next. For a word's docs, sized to what they say,
//! use an [`InfoCard`](super::InfoCard).
//!
//! It is set in the frame's label font ([`Frame::label_font`]); a value
//! that is code keeps its span's monospace family. The card takes no input.

use accesskit::{Node, Role};

use super::super::app::context::EventCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::color::Rgb;
use super::super::base::geometry::Rect;
use super::super::base::styled::{FontFamily, Span, StyledText, TextColor};
use super::super::base::theme::{LabelFont, Theme, ThemeToken};
use super::super::input::event::Input;
use super::super::render::icon::logical;
use super::super::render::paragraph::Paragraph;
use super::label::styled_paragraph;
use super::popup::{Popup, PopupSide};

// ========================================================================
// Constants
// ========================================================================

/// The space around the card's rows, in logical pixels.
const PADDING: f32 = 10.0;

/// The space between the labels' column and the values', in logical pixels.
const COLUMN_GAP: f32 = 16.0;

/// The space above a heading and on either side of a divider, in logical
/// pixels.
const SECTION_GAP: f32 = 6.0;

/// The space between a swatch and the value it shows, in logical pixels.
const SWATCH_GAP: f32 = 5.0;

/// A swatch's side, as a share of a line's height.
const SWATCH_SHARE: f32 = 0.7;

/// How wide the values' column is, in logical pixels: a longer value wraps.
const VALUE_WIDTH: f32 = 420.0;

/// The thickness of a divider and of a swatch's border, in logical pixels.
const STROKE: f32 = 1.0;

// ========================================================================
// Data Structures
// ========================================================================

/// A card of details about what is at its anchor.
///
/// ```
/// use misty::widgets::DetailCard;
/// use misty::{Rect, Rgb, Span, ThemeToken};
///
/// let span = |text: &str| Span::new(text, ThemeToken::Foreground.into());
/// let card = DetailCard::new("Color Inspector", Rect::new(40.0, 40.0, 8.0, 16.0))
///     .with_line(span("Accent").bold())
///     .with_divider()
///     .with_heading("Value")
///     .with_swatch_field("Hex", Rgb::new(0xc6, 0x78, 0xdd), span("#c678dd"))
///     .with_field("From", span("dark.kdl"));
/// # let _ = card;
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct DetailCard {
    /// What the card is about: it opens under it.
    anchor: Rect,
    /// Where it was drawn last, for screen readers.
    layout: Option<Layout>,
    /// What screen readers call it.
    name: String,
    /// What it says, from the top.
    rows: Vec<Row>,
    /// The fewest lines its last section has room for.
    section_lines: usize,
}

/// Where a card and its rows were drawn.
#[derive(Clone, Debug, PartialEq)]
struct Layout {
    /// The whole card.
    card: Rect,
    /// Each row, in order.
    rows: Vec<Rect>,
}

/// One row of a card.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    /// A hairline across the card.
    Divider,
    /// A label and its value.
    Field(Field),
    /// A section's title.
    Heading(String),
    /// Text across both columns.
    Line(StyledText),
}

/// A label with its value beside it.
#[derive(Clone, Debug, PartialEq)]
struct Field {
    /// What the value is.
    label: String,
    /// The color the value names, if it names one.
    swatch: Option<Rgb>,
    /// The value.
    value: StyledText,
}

/// A card's measures in one frame, in physical pixels.
struct Measures {
    /// How wide the rows are.
    inner: f32,
    /// How wide the labels' column is.
    label_width: f32,
    /// How tall a line is.
    line: f32,
    /// The space above a heading and around a divider.
    section_gap: f32,
    /// The thickness of a hairline.
    stroke: f32,
    /// The space after a swatch.
    swatch_gap: f32,
    /// A swatch's side.
    swatch_side: f32,
    /// Where the values' column starts, from the rows' left edge.
    value_x: f32,
}

// ========================================================================
// DetailCard Implementations
// ========================================================================

impl DetailCard {
    /// An empty card by `anchor`, what it tells about, called `name` by
    /// screen readers: under it, or over it where only there is room.
    pub fn new(name: impl Into<String>, anchor: Rect) -> Self {
        Self {
            anchor,
            layout: None,
            name: name.into(),
            rows: Vec::new(),
            section_lines: 0,
        }
    }

    /// This card with `text` across it under its last row, wrapped to its
    /// width: a title in larger spans, or an entry of a list.
    pub fn with_line(self, text: impl Into<StyledText>) -> Self {
        self.with_row(Row::Line(text.into()))
    }

    /// This card with a hairline across it under its last row.
    pub fn with_divider(self) -> Self {
        self.with_row(Row::Divider)
    }

    /// This card with a section titled `title` started under its last row.
    pub fn with_heading(self, title: impl Into<String>) -> Self {
        self.with_row(Row::Heading(title.into()))
    }

    /// This card with `value` under its last row, `label` before it.
    pub fn with_field(self, label: impl Into<String>, value: impl Into<StyledText>) -> Self {
        self.with_row(Row::Field(Field {
            label: label.into(),
            swatch: None,
            value: value.into(),
        }))
    }

    /// This card with `value` as [`DetailCard::with_field`] adds it, after
    /// a swatch of `color`, the color it names.
    pub fn with_swatch_field(
        self,
        label: impl Into<String>,
        color: Rgb,
        value: impl Into<StyledText>,
    ) -> Self {
        self.with_row(Row::Field(Field {
            label: label.into(),
            swatch: Some(color),
            value: value.into(),
        }))
    }

    /// This card with room for `lines` lines at least under its last
    /// heading, so it keeps its size while a list there grows and shrinks.
    pub fn with_section_lines(self, lines: usize) -> Self {
        Self {
            section_lines: lines,
            ..self
        }
    }

    /// Where the card was drawn last, or `None` before its first frame.
    pub fn rect(&self) -> Option<Rect> {
        self.layout.as_ref().map(|layout| layout.card)
    }

    /// Describes the card as last drawn to screen readers as `id`: a
    /// tooltip called by its name, holding its rows (the `index`th is child
    /// `index` of `id`), a field as its label and value. Nothing before the
    /// first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(layout) = &self.layout else {
            return;
        };
        let mut card = Node::new(Role::Tooltip);
        card.set_label(self.name.as_str());
        frame.enter_access(id, layout.card, card);
        for (index, (row, rect)) in self.rows.iter().zip(&layout.rows).enumerate() {
            let (role, label) = match row {
                Row::Divider => continue,
                Row::Field(field) => {
                    let value = styled_paragraph(&field.value).text();
                    (Role::Paragraph, format!("{}: {value}", field.label))
                }
                Row::Heading(title) => (Role::Heading, title.clone()),
                Row::Line(text) => (Role::Paragraph, styled_paragraph(text).text()),
            };
            let mut node = Node::new(role);
            node.set_label(label);
            frame.access(id.child(index as u64), *rect, node);
        }
        frame.leave_access();
    }

    /// This card with `row` under its last one.
    fn with_row(mut self, row: Row) -> Self {
        self.rows.push(row);
        self
    }

    /// The card's measures, its rows `room` wide at most.
    fn measures(&self, frame: &Frame, theme: &Theme, room: f32) -> Measures {
        let px = |pixels: f32| logical(pixels, frame.scale_factor());
        let label_width = self
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Field(field) => {
                    let label = token_paragraph(frame, theme, &field.label, ThemeToken::Muted);
                    Some(frame.paragraph_width(&label))
                }
                Row::Divider | Row::Heading(_) | Row::Line(_) => None,
            })
            .fold(0.0, f32::max)
            .ceil();
        let line = frame.ui_line_height();
        let value_x = label_width + px(COLUMN_GAP);
        Measures {
            inner: (value_x + px(VALUE_WIDTH)).min(room).max(0.0),
            label_width,
            line,
            section_gap: px(SECTION_GAP),
            stroke: px(STROKE),
            swatch_gap: px(SWATCH_GAP),
            swatch_side: (line * SWATCH_SHARE).round(),
            value_x,
        }
    }

    /// How tall each row is.
    fn row_heights(&self, frame: &Frame, theme: &Theme, measures: &Measures) -> Vec<f32> {
        let line = measures.line;
        let text_height = |text: &StyledText, width: f32| {
            let paragraph = label_paragraph(frame, theme, text);
            frame.measure_paragraph(&paragraph, width).max(line)
        };
        let mut above: Option<&Row> = None;
        self.rows
            .iter()
            .map(|row| {
                let height = match row {
                    Row::Divider => 2.0 * measures.section_gap + measures.stroke,
                    Row::Field(field) => text_height(&field.value, measures.value_width(field)),
                    // The card's top and a divider leave a gap of their own.
                    Row::Heading(_) => match above {
                        None | Some(Row::Divider) => line,
                        Some(Row::Field(_) | Row::Heading(_) | Row::Line(_)) => {
                            line + measures.section_gap
                        }
                    },
                    Row::Line(text) => text_height(text, measures.inner),
                };
                above = Some(row);
                height
            })
            .collect()
    }

    /// How much taller than its rows, `heights` tall, the card is, for its
    /// last section to have the room asked for.
    fn spare_height(&self, heights: &[f32], line: f32) -> f32 {
        let start = self
            .rows
            .iter()
            .rposition(|row| matches!(row, Row::Heading(_)))
            .map_or(0, |heading| heading + 1);
        let used: f32 = heights[start..].iter().sum();
        (self.section_lines as f32 * line - used).max(0.0)
    }
}

impl Widget for DetailCard {
    type Output = ();
    type Response = ();

    /// Takes no input: a card shows only what the app tells it.
    fn handle(&mut self, _input: &Input, _cx: &mut EventCx<'_>) {}

    /// Draws the card in the overlay by its anchor, inside `area`.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let scale_factor = frame.scale_factor();
        let padding = logical(PADDING, scale_factor);
        let margin = padding + Popup::inset(&theme.shape, scale_factor);
        let measures = self.measures(frame, theme, area.width - 2.0 * margin);
        let heights = self.row_heights(frame, theme, &measures);
        let spare = self.spare_height(&heights, measures.line);
        let width = measures.inner + 2.0 * margin;
        let height = heights.iter().sum::<f32>() + spare + 2.0 * margin;
        let popup = Popup::placed(frame, self.anchor, (width, height), PopupSide::Below, area);
        let content = popup.content(&theme.shape, scale_factor);
        let mut top = content.y + padding;
        let rects: Vec<Rect> = heights
            .iter()
            .map(|&height| {
                let rect = Rect::new(content.x + padding, top, measures.inner, height);
                top += height;
                rect
            })
            .collect();
        let open = popup.open(frame, theme);
        frame.overlay(|frame| {
            frame.clipped(content, |frame| {
                for (row, rect) in self.rows.iter().zip(&rects) {
                    match row {
                        Row::Divider => {
                            let y = (rect.y + measures.section_gap).round();
                            let rule = Rect::new(content.x, y, content.width, measures.stroke);
                            frame.fill_rect(rule, theme.border);
                        }
                        Row::Field(field) => draw_field(frame, theme, field, *rect, &measures),
                        Row::Heading(title) => {
                            let y = rect.y + rect.height - measures.line;
                            let at = Rect::new(rect.x, y, rect.width, measures.line);
                            let color = TextColor::Token(ThemeToken::Accent);
                            let title = Span::new(title.as_str(), color).emphasized(theme.emphasis);
                            let title = label_paragraph(frame, theme, &title.into());
                            frame.draw_paragraph(&title, at, theme);
                        }
                        Row::Line(text) => {
                            let text = label_paragraph(frame, theme, text);
                            frame.draw_paragraph(&text, *rect, theme);
                        }
                    }
                }
            });
        });
        frame.close_box(open);
        self.layout = Some(Layout {
            card: popup.rect(),
            rows: rects,
        });
    }
}

// ========================================================================
// Measures Implementations
// ========================================================================

impl Measures {
    /// How far `field`'s value starts past the start of its column.
    fn swatch_room(&self, field: &Field) -> f32 {
        match field.swatch {
            Some(_) => self.swatch_side + self.swatch_gap,
            None => 0.0,
        }
    }

    /// How wide `field`'s value may be.
    fn value_width(&self, field: &Field) -> f32 {
        (self.inner - self.value_x - self.swatch_room(field)).max(1.0)
    }
}

// ========================================================================
// Free Functions
// ========================================================================

/// Draws `field` in `rect`: its label, then a swatch of the color it names,
/// if any, and its value.
fn draw_field(frame: &mut Frame, theme: &Theme, field: &Field, rect: Rect, measures: &Measures) {
    let label = token_paragraph(frame, theme, &field.label, ThemeToken::Muted);
    let at = Rect::new(rect.x, rect.y, measures.label_width, measures.line);
    frame.draw_paragraph(&label, at, theme);
    let x = rect.x + measures.value_x;
    if let Some(color) = field.swatch {
        let side = measures.swatch_side;
        let y = rect.y + ((measures.line - side) / 2.0).round();
        // A border shows a color like the card's own.
        frame.fill_rect(Rect::new(x, y, side, side), theme.border);
        let edge = measures.stroke;
        let fill = (side - 2.0 * edge).max(0.0);
        frame.fill_rect(Rect::new(x + edge, y + edge, fill, fill), color);
    }
    let value = label_paragraph(frame, theme, &field.value);
    let at = Rect::new(
        x + measures.swatch_room(field),
        rect.y,
        measures.value_width(field),
        rect.height,
    );
    frame.draw_paragraph(&value, at, theme);
}

/// `text` in the color of `token`, as a paragraph in the label font.
fn token_paragraph(frame: &Frame, theme: &Theme, text: &str, token: ThemeToken) -> Paragraph {
    let text = StyledText::plain(text, TextColor::Token(token));
    label_paragraph(frame, theme, &text)
}

/// `text` as a paragraph in the frame's label font: every span in the
/// monospace family where labels are set on the cell grid.
fn label_paragraph(frame: &Frame, theme: &Theme, text: &StyledText) -> Paragraph {
    match frame.label_font(theme) {
        LabelFont::Cells => text
            .spans()
            .iter()
            .fold(Paragraph::new(), |paragraph, span| {
                paragraph.with(span.clone().family(FontFamily::Monospace))
            }),
        LabelFont::Proportional => styled_paragraph(text),
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;
    use crate::testing;

    /// The cell the cards here tell about.
    const ANCHOR: Rect = Rect::new(20.0, 20.0, 8.0, 16.0);

    /// The color the cards here show a swatch of.
    const PURPLE: Rgb = Rgb::new(0xc6, 0x78, 0xdd);

    fn span(text: impl Into<String>) -> Span {
        Span::new(text, TextColor::Token(ThemeToken::Foreground))
    }

    /// A card with a row of each kind, `entries` in its last section.
    fn card(entries: &[&str]) -> DetailCard {
        let card = DetailCard::new("Inspector", ANCHOR)
            .with_line(span("title"))
            .with_divider()
            .with_heading("Look")
            .with_swatch_field("Color", PURPLE, span("#c678dd"))
            .with_field("Style", span("bold"))
            .with_heading("Parts");
        entries
            .iter()
            .fold(card, |card, entry| card.with_line(span(*entry)))
    }

    /// Where `card` is drawn in a window `width` by `height`.
    fn drawn(card: DetailCard, width: u32, height: u32) -> Rect {
        let mut card = card;
        let mut frame = offscreen::plain_frame(width, height);
        let area = frame.bounds();
        card.draw(&mut frame, area, &Theme::dark());
        card.rect().expect("drawn")
    }

    #[test]
    fn test_a_card_keeps_its_size_while_its_last_section_fits_the_room_asked_for() {
        let size = |entries: &[&str]| {
            let rect = drawn(card(entries).with_section_lines(3), 900, 600);
            (rect.width, rect.height)
        };
        let few = size(&["one"]);
        assert_eq!(few, size(&["one", "two", "a longer third"]));
        assert!(
            size(&["1", "2", "3", "4"]).1 > few.1,
            "more entries grow it"
        );
    }

    #[test]
    fn test_a_long_value_wraps_onto_a_taller_card_no_wider() {
        let short = drawn(
            DetailCard::new("Card", ANCHOR).with_field("At", span("here")),
            900,
            600,
        );
        let long = "word ".repeat(60);
        let long = drawn(
            DetailCard::new("Card", ANCHOR).with_field("At", span(long)),
            900,
            600,
        );
        assert_eq!(long.width, short.width);
        assert!(long.height > short.height);
    }

    #[test]
    fn test_a_card_wraps_to_a_window_narrower_than_it() {
        let words = "word ".repeat(12);
        let line = || DetailCard::new("Card", ANCHOR).with_line(span(words.as_str()));
        let narrow = drawn(line(), 200, 600);
        assert!(narrow.width <= 200.0);
        assert!(
            narrow.height > drawn(line(), 900, 600).height,
            "its line wraps to the room rather than being cut"
        );
    }

    #[test]
    fn test_the_labels_follow_the_label_font_and_code_stays_monospace() {
        let frame = offscreen::plain_frame(300, 200);
        let text = StyledText::from(span("word")).with(span("code").family(FontFamily::Monospace));
        let shown = |theme: &Theme| label_paragraph(&frame, theme, &text);
        assert_eq!(shown(&Theme::dark()), styled_paragraph(&text));
        let grid = StyledText::from(span("word").family(FontFamily::Monospace))
            .with(span("code").family(FontFamily::Monospace));
        assert_eq!(
            shown(&Theme::dark().with_grid_look()),
            styled_paragraph(&grid)
        );
    }

    #[test]
    fn test_screen_readers_hear_the_card_by_name_and_each_row() {
        let mut card = card(&["one"]);
        let mut frame = offscreen::plain_frame(900, 600);
        card.access(&mut frame, FocusId::new("card"));
        assert!(
            !testing::ui_text(&frame, "Test").contains("Inspector"),
            "nothing before it is drawn"
        );
        let area = frame.bounds();
        card.draw(&mut frame, area, &Theme::dark());
        card.access(&mut frame, FocusId::new("card"));
        let text = testing::ui_text(&frame, "Test");
        for words in [
            "Tooltip \"Inspector\"",
            "Color: #c678dd",
            "Heading \"Parts\"",
            "one",
        ] {
            assert!(text.contains(words), "{words:?} in {text}");
        }
    }

    #[test]
    fn test_a_swatch_shows_the_color_its_value_names() {
        let theme = Theme::dark();
        let mut card =
            DetailCard::new("Card", ANCHOR).with_swatch_field("Color", PURPLE, span("x"));
        let mut at = None;
        let Some(snapshot) = offscreen::render(600, 200, |frame| {
            let area = frame.bounds();
            card.draw(frame, area, &theme);
            let room = area.width;
            let measures = card.measures(frame, &theme, room);
            let row = card.layout.as_ref().expect("drawn").rows[0];
            at = Some((
                row.x + measures.value_x + measures.swatch_side / 2.0,
                row.y + measures.line / 2.0,
            ));
        }) else {
            return;
        };
        let (x, y) = at.expect("drawn");
        snapshot.assert_pixel(x, y, PURPLE, "the swatch");
    }
}
