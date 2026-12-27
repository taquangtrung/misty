//! [`InfoCard`]: a card of text an editor hangs over a word, telling about
//! it: what a language server says of a name, the problems found there, the
//! signature being typed. It opens above the word, or under it where there
//! is no room above, in the frame's label font
//! ([`Frame::label_font`]), each line in the styles the app gives it (code
//! in its syntax colors, docs with their emphasis). A card of code is drawn
//! inside [`Frame::with_label_font`] for the cell grid, or keeps its code
//! in spans of the monospace family.
//!
//! A line wider than the card's widest, 90 text units unless
//! [`InfoCard::with_max_width`] says otherwise, is wrapped (on the grid,
//! folded at a space, or at the limit where it has none), and a card longer
//! than its most lines, 18 unless [`InfoCard::with_max_lines`] says
//! otherwise, is cut there, ending in an ellipsis. What kind of thing the card is about
//! (a problem's kind and what found it) can sit apart at its foot, dimmed,
//! under a hairline: [`InfoCard::with_footer`].
//!
//! The card takes no input; the app shows it while the pointer rests on the
//! word, or while the cursor is in it, and drops it after.

use super::super::app::context::EventCx;
use super::super::app::control::MeasureCx;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::geometry::{Point, Rect};
use super::super::base::styled::{Span, StyledText, TextColor};
use super::super::base::text::{self, ELLIPSIS};
use super::super::base::theme::{LabelFont, Theme, ThemeToken};
use super::super::input::event::Input;
use super::super::render::icon::logical;
use super::super::render::layout::{Extent, Length, TextUnit};
use super::super::render::paragraph::Paragraph;
use super::label::{label_space, styled_paragraph};
use super::popup::{Popup, PopupSide};

// ========================================================================
// Constants
// ========================================================================

/// The most lines a card shows unless told otherwise
/// ([`InfoCard::with_max_lines`]); past them it ends in an ellipsis.
const MAX_LINES: usize = 18;

/// The widest a line is drawn before it is folded unless told otherwise
/// ([`InfoCard::with_max_width`]), in [`label_space`] units: cells on the
/// grid.
const MAX_LINE_SPACES: f32 = 90.0;

/// The space above and below the body and the foot, in logical pixels.
const PADDING_Y: f32 = 5.0;

/// The thickness of the hairline over the foot, in logical pixels.
const DIVIDER: f32 = 1.0;

// ========================================================================
// Data Structures
// ========================================================================

/// One line of a card laid out, and how tall it is drawn.
struct Placed {
    /// How tall it is, in physical pixels.
    height: f32,
    /// What it draws.
    shown: Shown,
}

/// A line of a card in the font it is drawn in.
enum Shown {
    /// A line of cells, folded to fit.
    Cells(StyledText),
    /// A paragraph in the proportional font, wrapped to fit.
    Paragraph(Paragraph),
}

/// A card's lines laid out in its font.
struct Laid {
    /// The body's lines.
    body: Vec<Placed>,
    /// The foot's lines, empty for a card with none.
    footer: Vec<Placed>,
    /// How wide the widest line is, in physical pixels.
    width: f32,
}

/// A card of text over the word it tells about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InfoCard {
    /// The word's first cell: the card opens over it.
    anchor: Rect,
    /// What kind of thing the card is about, said at its foot.
    footer: Option<String>,
    /// What it says, one entry per line.
    lines: Vec<StyledText>,
    /// The most lines it shows, as the app asked; `None` for
    /// [`MAX_LINES`].
    max_lines: Option<usize>,
    /// The widest a line is drawn, as the app asked; `None` for
    /// [`MAX_LINE_SPACES`] text units.
    max_width: Option<Extent>,
}

// ========================================================================
// InfoCard Implementations
// ========================================================================

impl InfoCard {
    /// A card saying `lines`, each in its own styles, over `anchor`, the
    /// first cell of the word it tells about.
    pub fn new(lines: Vec<StyledText>, anchor: Rect) -> Self {
        Self {
            anchor,
            footer: None,
            lines,
            max_lines: None,
            max_width: None,
        }
    }

    /// This card showing `lines` lines at most (one at least), rather than
    /// 18, ending in an ellipsis past them.
    pub fn with_max_lines(self, lines: usize) -> Self {
        Self {
            max_lines: Some(lines.max(1)),
            ..self
        }
    }

    /// This card folding its lines at `width`, rather than 90 text units,
    /// and narrower where they are short or the window is.
    /// [`Extent::Fraction`] is a share of the area it is drawn over;
    /// [`Extent::Auto`] lets a line run across it.
    pub fn with_max_width(self, width: Extent) -> Self {
        Self {
            max_width: Some(width),
            ..self
        }
    }

    /// A card saying `text`, one line per line, in the foreground color,
    /// over `anchor`.
    pub fn plain(text: &str, anchor: Rect) -> Self {
        let color = TextColor::Token(ThemeToken::Foreground);
        let lines = text
            .lines()
            .map(|line| StyledText::plain(line, color))
            .collect();
        Self::new(lines, anchor)
    }

    /// This card with `footer` at its foot, dimmed under a hairline: what
    /// the card is about, as `rustc(E0308)` under a problem.
    pub fn with_footer(self, footer: impl Into<String>) -> Self {
        Self {
            footer: Some(footer.into()),
            ..self
        }
    }

    /// Moves the card over `anchor`.
    pub fn set_anchor(&mut self, anchor: Rect) {
        self.anchor = anchor;
    }

    /// The widest a line is drawn over `area`, in pixels.
    fn widest(&self, frame: &Frame, theme: &Theme, area: Rect) -> f32 {
        let measure = MeasureCx::new(frame, theme);
        let unit = TextUnit {
            across: measure.label_space,
            down: measure.label_line,
        };
        let width = self.max_width.unwrap_or(Extent::Text(MAX_LINE_SPACES));
        match width.length(true, unit, measure.scale_factor) {
            Length::Fixed(pixels) => pixels,
            Length::Percent(share) => share * area.width,
            Length::Auto | Length::Flex(_) => area.width,
        }
    }
}

impl Widget for InfoCard {
    type Output = ();
    type Response = ();

    /// Takes no input: a card shows only what the app tells it.
    fn handle(&mut self, _input: &Input, _cx: &mut EventCx<'_>) {}

    /// Draws the card in the overlay over its anchor, inside `area`, in
    /// the frame's label font.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let scale_factor = frame.scale_factor();
        let padding = label_space(frame, theme).round();
        let padding_y = logical(PADDING_Y, scale_factor);
        let divider = logical(DIVIDER, scale_factor);
        let inset = Popup::inset(&theme.shape, scale_factor);
        let room = (area.width - 2.0 * (padding + inset)).min(self.widest(frame, theme, area));
        let max_lines = self.max_lines.unwrap_or(MAX_LINES);
        let muted = TextColor::Token(ThemeToken::Muted);
        let footer: Vec<StyledText> = self
            .footer
            .iter()
            .flat_map(|footer| footer.lines())
            .map(|line| StyledText::plain(line, muted))
            .collect();
        let laid = match frame.label_font(theme) {
            LabelFont::Cells => lay_out_cells(frame, (&self.lines, &footer), room, max_lines),
            LabelFont::Proportional => {
                lay_out_paragraphs(frame, (&self.lines, &footer), room, max_lines)
            }
        };
        if laid.body.is_empty() {
            return;
        }
        let total = |lines: &[Placed]| lines.iter().map(|line| line.height).sum::<f32>();
        let width = (laid.width + 2.0 * (padding + inset)).ceil();
        let body_height = total(&laid.body) + 2.0 * padding_y;
        let footer_height = match laid.footer.is_empty() {
            true => 0.0,
            false => divider + total(&laid.footer) + 2.0 * padding_y,
        };
        let height = body_height + footer_height + 2.0 * inset;
        let popup = Popup::placed(frame, self.anchor, (width, height), PopupSide::Above, area);
        let style = theme
            .shape
            .floating_box(theme.raised, theme.border, scale_factor);
        let content = popup.content(&theme.shape, scale_factor);
        let left = content.x + padding;
        frame.overlay(|frame| {
            let open = frame.open_box(popup.rect(), &style);
            draw_lines(
                frame,
                &laid.body,
                Point::new(left, content.y + padding_y),
                content,
                theme,
            );
            if !laid.footer.is_empty() {
                let rule = content.y + body_height;
                frame.fill_rect(
                    Rect::new(content.x, rule, content.width, divider),
                    theme.border,
                );
                let top = rule + divider + padding_y;
                draw_lines(frame, &laid.footer, Point::new(left, top), content, theme);
            }
            frame.close_box(open);
        });
    }
}

// ========================================================================
// Free Functions
// ========================================================================

/// `body` and `footer` laid out on the cell grid, `room` pixels wide at
/// most: each line folded to fit, as [`card_lines`] does the body, cut
/// after `max_lines`.
fn lay_out_cells(
    frame: &Frame,
    (body, footer): (&[StyledText], &[StyledText]),
    room: f32,
    max_lines: usize,
) -> Laid {
    let metrics = frame.cell_metrics();
    let cells = metrics.cols_in(room).max(1);
    let placed = |line: StyledText| Placed {
        height: metrics.height,
        shown: Shown::Cells(line),
    };
    let body = card_lines(body, cells, max_lines);
    let footer: Vec<StyledText> = footer.iter().flat_map(|line| fold(line, cells)).collect();
    let widest = body.iter().chain(&footer).map(StyledText::width).max();
    Laid {
        width: widest.unwrap_or(0) as f32 * metrics.width,
        body: body.into_iter().map(placed).collect(),
        footer: footer.into_iter().map(placed).collect(),
    }
}

/// `body` and `footer` laid out in the proportional font, as wide as the
/// widest line but no wider than `room`: each line a paragraph wrapped to
/// that, blank lines at the body's end dropped, and the body cut after
/// `max_lines` lines, ending in an ellipsis.
fn lay_out_paragraphs(
    frame: &Frame,
    (body, footer): (&[StyledText], &[StyledText]),
    room: f32,
    max_lines: usize,
) -> Laid {
    let line = frame.ui_line_height();
    let widest = room.max(1.0);
    let mut body = body.to_vec();
    while body.last().is_some_and(|line| line.width() == 0) {
        body.pop();
    }
    let width = body
        .iter()
        .chain(footer)
        .map(|text| frame.paragraph_width(&styled_paragraph(text)).ceil())
        .fold(0.0, f32::max)
        .min(widest);
    let placed = |text: &StyledText| {
        let paragraph = styled_paragraph(text);
        Placed {
            height: frame.measure_paragraph(&paragraph, width).max(line),
            shown: Shown::Paragraph(paragraph),
        }
    };
    let limit = max_lines as f32 * line;
    let mut used = 0.0;
    let mut kept = Vec::new();
    for text in &body {
        let mut next = placed(text);
        if used + next.height > limit {
            // Lines that fit of the one that does not, then the ellipsis.
            let room = ((limit - used) / line).floor() * line;
            if room > 0.0 {
                next.height = room;
                kept.push(next);
            }
            let more = text.spans().first().map(|span| Span {
                text: ELLIPSIS.to_string(),
                ..span.clone()
            });
            kept.extend(more.map(|span| placed(&StyledText::from(span))));
            break;
        }
        used += next.height;
        kept.push(next);
    }
    Laid {
        body: kept,
        footer: footer.iter().map(placed).collect(),
        width,
    }
}

/// Draws `lines` one under another from `origin`, clipped to `clip`.
fn draw_lines(frame: &mut Frame, lines: &[Placed], origin: Point, clip: Rect, theme: &Theme) {
    let mut top = origin.y;
    for line in lines {
        match &line.shown {
            Shown::Cells(text) => {
                frame.draw_text(text, Point::new(origin.x, top), clip, theme);
            }
            Shown::Paragraph(paragraph) => {
                let width = clip.x + clip.width - origin.x;
                let rect = Rect::new(origin.x, top, width, line.height);
                frame.clipped(rect, |frame| {
                    frame.draw_paragraph(paragraph, rect, theme);
                });
            }
        }
        top += line.height;
    }
}

/// `lines` as a card draws them: each folded to `cells`, blank lines at the
/// end dropped, and the whole cut to `max_lines`, ending in an ellipsis
/// line in the style of the last line kept.
fn card_lines(lines: &[StyledText], cells: usize, max_lines: usize) -> Vec<StyledText> {
    let mut folded: Vec<StyledText> = lines.iter().flat_map(|line| fold(line, cells)).collect();
    while folded.last().is_some_and(|line| line.width() == 0) {
        folded.pop();
    }
    if folded.len() > max_lines {
        folded.truncate(max_lines);
        let more = folded
            .last()
            .and_then(|line| line.spans().first())
            .map(|span| Span {
                text: ELLIPSIS.to_string(),
                ..span.clone()
            });
        folded.extend(more.map(StyledText::from));
    }
    folded
}

/// `line` folded into lines of at most `cells` cells, its trailing blanks
/// dropped: each cut after the last space that fits, or at the limit where
/// none does, the spaces at the fold dropped and every char keeping its
/// span's style.
fn fold(line: &StyledText, cells: usize) -> Vec<StyledText> {
    let mut rest: Vec<(char, usize)> = line
        .spans()
        .iter()
        .enumerate()
        .flat_map(|(index, span)| span.text.chars().map(move |c| (c, index)))
        .collect();
    while rest.last().is_some_and(|(c, _)| *c == ' ') {
        rest.pop();
    }
    let mut lines = Vec::new();
    loop {
        let mut used = 0;
        let fits = rest
            .iter()
            .take_while(|(c, _)| {
                used += text::char_width(*c);
                used <= cells
            })
            .count();
        if fits == rest.len() {
            lines.push(styled(line, &rest));
            return lines;
        }
        let cut = rest[..=fits]
            .iter()
            .rposition(|(c, _)| *c == ' ')
            .filter(|at| *at > 0)
            .unwrap_or(fits.max(1));
        lines.push(styled(line, &rest[..cut]));
        let spaces = rest[cut..].iter().take_while(|(c, _)| *c == ' ').count();
        rest.drain(..cut + spaces);
    }
}

/// `chars`, each with the index of the span of `line` it came from, as a
/// line of runs in those spans' styles.
fn styled(line: &StyledText, chars: &[(char, usize)]) -> StyledText {
    let mut styled = StyledText::new();
    for run in chars.chunk_by(|a, b| a.1 == b.1) {
        styled.push(Span {
            text: run.iter().map(|(c, _)| c).collect(),
            ..line.spans()[run[0].1].clone()
        });
    }
    styled
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;
    use crate::base::color::Rgba;

    fn texts(lines: &[StyledText]) -> Vec<String> {
        let text = |line: &StyledText| line.spans().iter().map(|span| span.text.clone()).collect();
        lines.iter().map(text).collect()
    }

    fn plain(text: &str) -> StyledText {
        StyledText::plain(text, TextColor::Token(ThemeToken::Foreground))
    }

    #[test]
    fn test_a_long_line_folds_at_its_last_space_that_fits() {
        let lines = fold(&plain("fn parse(input: &str)   "), 12);
        assert_eq!(texts(&lines), ["fn", "parse(input:", "&str)"]);
    }

    #[test]
    fn test_a_line_with_no_space_folds_at_the_limit() {
        let lines = fold(&plain("abcdefghij"), 4);
        assert_eq!(texts(&lines), ["abcd", "efgh", "ij"]);
    }

    #[test]
    fn test_a_folded_line_keeps_each_chars_style() {
        let line = StyledText::new()
            .with(Span::new("let ", TextColor::Token(ThemeToken::Accent)).bold())
            .with(Span::new("value", TextColor::Token(ThemeToken::Foreground)));
        let lines = fold(&line, 6);
        assert_eq!(texts(&lines), ["let", "value"]);
        assert!(lines[0].spans()[0].bold, "the keyword stays bold");
        assert!(!lines[1].spans()[0].bold, "the name stays plain");
    }

    #[test]
    fn test_a_wide_char_counts_two_cells() {
        let lines = fold(&plain("漢字漢字"), 5);
        assert_eq!(texts(&lines), ["漢字", "漢字"]);
    }

    #[test]
    fn test_a_long_card_is_cut_to_the_most_lines_and_ends_in_an_ellipsis() {
        let lines: Vec<StyledText> = (0..30).map(|n| plain(&n.to_string())).collect();
        let card = card_lines(&lines, 90, MAX_LINES);
        assert_eq!(card.len(), MAX_LINES + 1);
        assert_eq!(texts(&card).last().map(String::as_str), Some("\u{2026}"));
    }

    #[test]
    fn test_blank_lines_at_the_end_are_dropped() {
        let card = card_lines(&[plain("docs"), plain(""), plain("  ")], 90, MAX_LINES);
        assert_eq!(texts(&card), ["docs"]);
    }

    #[test]
    fn test_the_card_is_set_in_the_label_font_and_on_the_grid_when_asked() {
        let theme = Theme::dark();
        let word = Rect::new(20.0, 150.0, 8.0, 16.0);
        let shaped = |grid: bool| {
            let mut frame = offscreen::plain_frame(300, 200);
            let mut card = InfoCard::plain("a value", word);
            match grid {
                true => frame.with_label_font(LabelFont::Cells, |frame| {
                    card.draw(frame, frame.bounds(), &theme);
                }),
                false => card.draw(&mut frame, Rect::new(0.0, 0.0, 300.0, 200.0), &theme),
            }
            let wrapped = frame
                .overlay
                .text()
                .iter()
                .any(|segment| segment.wrap.is_some());
            (wrapped, crate::testing::drawn_text(&frame).concat())
        };
        assert_eq!(shaped(false), (true, "a value".to_owned()), "proportional");
        assert_eq!(shaped(true), (false, "a value".to_owned()), "on the grid");
    }

    #[test]
    fn test_a_long_line_wraps_in_the_proportional_font_and_a_long_card_is_cut() {
        let frame = offscreen::plain_frame(300, 200);
        let words = StyledText::plain("word ".repeat(60), TextColor::Token(ThemeToken::Foreground));
        let laid = lay_out_paragraphs(&frame, (&[words], &[]), 300.0, MAX_LINES);
        let line = frame.ui_line_height();
        assert!(laid.width <= 300.0, "no wider than the room");
        assert!(laid.body[0].height > line, "wrapped onto more lines");
        let many = vec![StyledText::plain("line", TextColor::Token(ThemeToken::Foreground)); 40];
        let laid = lay_out_paragraphs(&frame, (&many, &[]), 300.0, MAX_LINES);
        assert_eq!(
            laid.body.len(),
            MAX_LINES + 1,
            "the lines kept and the ellipsis"
        );
        let laid = lay_out_paragraphs(&frame, (&many, &[]), 300.0, 5);
        assert_eq!(laid.body.len(), 6, "the app's most lines");
    }

    #[test]
    fn test_the_app_sets_how_wide_a_card_folds_its_lines() {
        let frame = offscreen::plain_frame(1200, 200);
        let theme = Theme::dark();
        let area = frame.bounds();
        let card = InfoCard::plain("docs", Rect::default());
        let space = label_space(&frame, &theme);
        assert!((card.widest(&frame, &theme, area) - MAX_LINE_SPACES * space).abs() < 0.5);
        let half = card.clone().with_max_width(Extent::Fraction(0.5));
        assert!((half.widest(&frame, &theme, area) - 600.0).abs() < 0.5);
        let narrow = card.with_max_width(Extent::Text(20.0));
        assert!((narrow.widest(&frame, &theme, area) - 20.0 * space).abs() < 0.5);
        let folded = card_lines(&[plain(&"word ".repeat(10))], 20, MAX_LINES);
        assert!(folded.iter().all(|line| line.width() <= 20));
    }

    #[test]
    fn test_the_card_opens_over_its_word_with_a_hairline_over_its_foot() {
        let theme = Theme::dark().with_grid_look();
        let word = Rect::new(20.0, 150.0, 8.0, 16.0);
        let mut card = InfoCard::plain("a value", word).with_footer("rustc(E0308)");
        let Some(snapshot) = offscreen::render(300, 200, |frame| {
            frame.clear(Rgba::from(theme.background));
            card.draw(frame, frame.bounds(), &theme);
        }) else {
            return;
        };
        snapshot.assert_pixel(22.0, 149.0, theme.border, "the card's bottom edge");
        snapshot.assert_pixel(22.0, 152.0, theme.background, "the word is uncovered");
        let metrics = snapshot.metrics();
        let inset = Popup::inset(&theme.shape, 1.0);
        let top = 150.0 - (2.0 * metrics.height + 4.0 * PADDING_Y + DIVIDER + 2.0 * inset);
        let rule = top + inset + metrics.height + 2.0 * PADDING_Y;
        snapshot.assert_pixel(22.0, rule, theme.border, "the hairline over the foot");
        snapshot.assert_pixel(22.0, rule - 2.0, theme.raised, "the card's body");
    }
}
