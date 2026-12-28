//! [`TextField`]: a one-line text input for a rename box, an address bar,
//! a picker's query, or a setting's text. It keeps its text, a caret, and
//! a selection, and answers the keys every text field does:
//!
//! - typing, Backspace and Delete, over the selection when there is one;
//! - Left, Right, Home, and End, Ctrl+Left and Ctrl+Right by words, each
//!   extending the selection with Shift;
//! - the Emacs and readline keys `C-a`, `C-e`, `C-b`, `C-f`, `C-d`, `C-h`,
//!   `C-k`, `C-t`, `C-u`, `C-w`, `C-y`, `M-b`, `M-f`, `M-d`, and `M-y`,
//!   kills kept on a kill ring apart from the clipboard: kills in a row
//!   join into one, `C-y` yanks the newest, and `M-y` right after a yank
//!   puts the next older one in its place, one kill ring for every field
//!   of the thread;
//! - more of Emacs's: `M-t` transposes words, `M-u`, `M-l`, and `M-c`
//!   change the case to the end of the word, `M-m` goes to the first
//!   non-blank, `M-<` and `M->` to the ends, `M-SPC` leaves one space,
//!   `C-/` and `C-_` undo; `C-SPC` sets the mark, the motions growing the
//!   region from it, `M-w` copies it, `C-w` kills it, `C-x C-x` swaps its
//!   ends, and `C-g` drops it; `M-` and digits give the next key a count;
//! - copy, cut, paste, undo, and redo on the primary modifier (Ctrl, or
//!   Cmd on macOS) with C, X, V, Z, and Shift+Z, plus Ctrl+Insert and
//!   Shift+Insert, through a [`SystemClipboard`]; Cmd+A selects all on
//!   macOS, where it is free (elsewhere Ctrl+A is the line start).
//!
//! Enter, Esc, Tab, the vertical keys, and chords it does not know are
//! [`TextFieldResponse::Ignored`], for the app to submit, cancel, or move
//! the focus with. The pointer places the caret, a drag selects, a double
//! click selects a word and a triple click everything. On X11 and Wayland
//! the selected text goes to the primary selection, and a middle click
//! pastes the primary selection where it lands. Text an input
//! method composes shows underlined at the caret. Text longer than the
//! field scrolls sideways to keep the caret in sight. An empty field shows
//! its placeholder. The field draws its caret only while the app says it
//! is focused, and with a frame its border turns the accent color then.
//!
//! A field lays its text, its placeholder, and a composition out in the
//! proportional font, and the caret, the selection, and the pointer follow
//! each glyph's shape, unless built [`TextField::with_monospace_font`]:
//! then its text sits on the cell grid, each character in its cells, as
//! code wants. The choice is the field's, not the theme's: the theme's
//! [`LabelFont`](crate::LabelFont) sets labels, while typed text is
//! content, which keeps its font either way.
//!
//! Right-to-left text (Hebrew, Arabic) shows in its visual order. The arrow
//! keys move the caret the way they point, the selection covers the
//! characters it holds wherever they show, and a press lands on the one
//! under it. The Emacs keys (`C-f`, `C-b`) and Home and End go by the order
//! the text is written in.

pub(super) mod line;

use std::iter;
use std::ops::Range;
use std::sync::OnceLock;
use std::time::Instant;

use accesskit::{Action, Node, Role};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::Control;
use super::super::app::control::MeasureCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::ime::{Preedit, PreeditChange};
use super::super::app::mirror::Flip;
use super::super::app::widget::{Response, Widget};
use super::super::base::bidi;
use super::super::base::box_style::{Border, BoxStyle};
use super::super::base::clock;
use super::super::base::color::Rgba;
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::list::scroll_to_show;
use super::super::base::look::{Interaction, Role as LookRole};
use super::super::base::motion::Blink;
use super::super::base::styled::{Span, StyledText, TextColor};
use super::super::base::text;
use super::super::base::theme::{LabelFont, Theme, ThemeToken};
use super::super::input::click::is_double_click;
use super::super::input::event::{ImeInput, Input, PointerButton};
use super::super::platform::clipboard::{ClipboardKind, HAS_PRIMARY_SELECTION, SystemClipboard};
use super::super::render::font::CellMetrics;
use super::super::render::icon::{Icon, logical};
use super::super::render::image::Svg;
use super::super::render::paragraph::{Paragraph, ParagraphLayout};
use super::label::{draw_label, fit_proportional, label_space, label_width, styled_paragraph};
use super::text_drag::{HeldText, TextDrag};
use super::text_runs::{TextLine, TextRuns};
use crate::base::cursor::CursorIcon;

use line::{Case, Edit, LineEdit, TextRow};

// ========================================================================
// Constants
// ========================================================================

/// The width of the caret, in logical pixels.
pub(super) const CARET_WIDTH: f32 = 2.0;

/// The thickness of a framed field's border, in logical pixels.
pub(super) const BORDER: f32 = 1.0;

/// The space above and below the text inside a frame, in logical pixels.
pub(super) const PADDING_Y: f32 = 3.0;

/// The space between a frame and the text, in [`label_space`](super::label::label_space) units.
const PADDING_SPACES: f32 = 1.0;

/// The radix of a count's digits.
const DIGIT_RADIX: u32 = 10;

/// What a masked field draws for each character of its text.
const MASK: char = '\u{2022}';

/// The presses that make a triple click, which selects everything.
pub(super) const TRIPLE_CLICK: u8 = 3;

/// The color of the text.
pub(super) const TEXT_COLOR: TextColor = TextColor::Token(ThemeToken::Foreground);

/// The color of the placeholder.
pub(super) const PLACEHOLDER_COLOR: TextColor = TextColor::Token(ThemeToken::Muted);

/// The width a proportional field's text is shaped at: wider than any line
/// a window shows, so it never wraps.
pub(super) const UNWRAPPED_WIDTH: f32 = 1.0e6;

/// The magnifying glass a search field shows at its left, drawn in the
/// theme's muted color.
const SEARCH_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="6.5" cy="6.5" r="4.5" fill="none" stroke="black" stroke-width="1.5"/><path d="M10 10l4 4" stroke="black" stroke-width="1.5" stroke-linecap="round"/></svg>"#;

/// The search icon's and the clear button's share of a row's height.
const ICON_SHARE: f32 = 0.8;

/// The clear button's cross and the thickness of its strokes, in logical
/// pixels.
const CLEAR_CROSS: f32 = 8.0;
const CLEAR_STROKE: f32 = 1.0;

/// The space between the search icon, the clear button, or the hint and
/// the text, in [`label_space`](super::label::label_space) units.
const ADORNMENT_GAP_SPACES: f32 = 0.5;

/// The space before an empty field's placeholder, so the caret at the
/// field's start stands clear of it rather than against its first letter,
/// in [`label_space`](super::label::label_space) units of the field's font: cells on the grid.
pub(crate) const PLACEHOLDER_INDENT_SPACES: f32 = 0.5;

// ========================================================================
// Data Structures
// ========================================================================

/// A one-line text input. The app owns it, hands it the keys and pointer
/// events of the window while it has the focus, and draws it each frame.
#[derive(Clone, Debug, Default)]
pub struct TextField {
    /// The caret's blink.
    blink: Blink,
    /// The last press and how many quick presses on one spot led to it.
    clicks: Option<Clicks>,
    /// Whether a left press in the field is held, selecting as it moves.
    dragging: bool,
    /// What gives the arrow keys back the way they point in a window laid
    /// out from right to left.
    flip: Flip,
    /// Whether the app gave the field the focus.
    focused: bool,
    /// Whether the field draws its own background and border.
    framed: bool,
    /// Whether a framed field leaves its border out, drawing only its
    /// background.
    borderless: bool,
    /// What it shows at its right end while empty and without the
    /// keyboard, such as the key that reaches it.
    hint: String,
    /// The name screen readers give it, if any.
    label: Option<String>,
    /// What it shows at its right end while it holds text, such as how
    /// many rows the text matched.
    status: String,
    /// Where the field was drawn last, or `None` before the first frame.
    layout: Option<FieldLayout>,
    /// The text, caret, and selection.
    line: LineEdit,
    /// What an empty field shows.
    placeholder: String,
    /// Whether the text is never shown, each character drawn as a mask,
    /// and never copied out, as a password's.
    masked: bool,
    /// Whether the text is laid out on the cell grid rather than in the
    /// proportional font.
    monospace: bool,
    /// Where the pointer is, or `None` when it is outside the window.
    pointer: Option<Point>,
    /// Text an input method is composing at the caret.
    preedit: Option<Preedit>,
    /// The selection last written to the primary selection, until the
    /// selection is dropped.
    primary_range: Option<Range<usize>>,
    /// The first cell of the text in sight, on the cell grid.
    scroll: usize,
    /// How far the text is scrolled out of sight to the left, in pixels,
    /// in the proportional font.
    scroll_x: f32,
    /// Whether it is a search field: a magnifying glass at its left, and a
    /// button clearing the text at its right while there is any.
    search: bool,
    /// The drags of its selection and of text over it.
    text_drag: TextDrag,
}

/// What became of a key or event offered to a [`TextField`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum TextFieldResponse {
    /// The text changed: read it with [`TextField::text`].
    Changed,
    /// The field used it without changing the text (the caret or the
    /// selection moved, or something was copied).
    Handled,
    /// Not the field's: the app may act on it.
    Ignored,
}

/// What the app's state says a [`TextField`] shows, for
/// [`Control::sync`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextFieldProps<'a> {
    /// The name screen readers give it, if any.
    pub label: Option<&'a str>,
    /// What it shows while empty.
    pub placeholder: &'a str,
    /// The text.
    pub text: &'a str,
}

/// The last press on a field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Clicks {
    /// When and where it was.
    at: (Instant, Point),
    /// How many quick presses on one spot it ended: 1, 2, or 3.
    pub(super) count: u8,
}

/// Where a field's text was drawn.
#[derive(Clone, Debug, PartialEq)]
struct FieldLayout {
    /// The whole field, frame included.
    area: Rect,
    /// The caret's cell.
    caret: Rect,
    /// The button clearing a search field's text, while it shows.
    clear: Option<Rect>,
    /// What turns the window around for text on the cell grid, which starts
    /// at the left of a window laid out from right to left too.
    flip: Flip,
    /// Where each glyph of the text landed, in the proportional font;
    /// `None` on the cell grid or while the placeholder shows.
    glyphs: Option<ShownLine>,
    /// The window's cell size.
    metrics: CellMetrics,
    /// The window's scale factor.
    scale_factor: f64,
    /// The text's room, where its first cell in sight starts.
    text: Rect,
}

/// The text a proportional field drew, a composition included, and where
/// its glyphs landed. Offsets into it are offsets into the field's text
/// moved past the composition.
#[derive(Clone, Debug, PartialEq)]
struct ShownLine {
    /// Where its glyphs landed in the window.
    glyphs: ParagraphLayout,
    /// The composition's bytes in it, or `None` without one.
    preedit: Option<Range<usize>>,
}

// ========================================================================
// TextField Implementations
// ========================================================================

impl TextField {
    // --------------------------------------------------------------------
    // Building
    // --------------------------------------------------------------------

    /// An empty, unframed field without a placeholder.
    pub fn new() -> Self {
        Self::default()
    }

    /// A field holding `text` (line breaks and other control characters
    /// left out), the caret at its end.
    pub fn with_text(text: &str) -> Self {
        Self {
            line: LineEdit::with_text(text),
            ..Self::default()
        }
    }

    /// This field named `label` for screen readers, as the label beside it
    /// says what it holds.
    pub fn with_label(self, label: impl Into<String>) -> Self {
        Self {
            label: Some(label.into()),
            ..self
        }
    }

    /// This field showing `placeholder` while it is empty.
    pub fn with_placeholder(self, placeholder: impl Into<String>) -> Self {
        Self {
            placeholder: placeholder.into(),
            ..self
        }
    }

    /// This field drawing its own background and a border around the text
    /// (accent while focused), as a form input does; without it, only the
    /// text, selection, and caret are drawn, for a field inside a bar.
    pub fn with_frame(self) -> Self {
        Self {
            framed: true,
            ..self
        }
    }

    /// This framed field drawing its background but no border, focused or
    /// not: for a field in a header line, whose caret shows it has the
    /// keyboard.
    pub fn without_border(self) -> Self {
        Self {
            borderless: true,
            ..self
        }
    }

    /// This field as a search box: a magnifying glass at its left, and at
    /// its right, while it holds text, a button that clears it, reported
    /// as [`TextFieldResponse::Changed`].
    pub fn with_search(self) -> Self {
        Self {
            search: true,
            ..self
        }
    }

    /// This field showing `hint` at its right end, muted, while it is
    /// empty and without the keyboard: the key that reaches it, say.
    pub fn with_hint(self, hint: impl Into<String>) -> Self {
        Self {
            hint: hint.into(),
            ..self
        }
    }

    /// Shows `hint` as [`TextField::with_hint`] does from the next draw on.
    pub fn set_hint(&mut self, hint: &str) {
        if self.hint != hint {
            hint.clone_into(&mut self.hint);
        }
    }

    /// This field showing `status` at its right end, muted, while it holds
    /// text: how many rows a filter's text matched, say. Screen readers
    /// read it as the field's description.
    pub fn with_status(self, status: impl Into<String>) -> Self {
        Self {
            status: status.into(),
            ..self
        }
    }

    /// Shows `status` as [`TextField::with_status`] does from the next draw
    /// on.
    pub fn set_status(&mut self, status: &str) {
        if self.status != status {
            status.clone_into(&mut self.status);
        }
    }

    /// This field laying its text, placeholder, and any composition out on
    /// the monospace cell grid, each character a cell wide (two for a wide
    /// one), as code wants, rather than in the proportional font a field's
    /// text is set in. The caret, the selection, and pointer presses
    /// follow the glyphs either way. Typed text is content, so the theme's
    /// [`LabelFont`](crate::LabelFont) does not choose this for the field.
    pub fn with_monospace_font(self) -> Self {
        Self {
            monospace: true,
            ..self
        }
    }

    /// This field masking its text, as a password field does: each
    /// character is drawn as a dot, the text is never copied or cut to the
    /// clipboard nor written to the primary selection (pasting still
    /// works), a double click selects it all rather than a word, an input
    /// method composes nothing in sight, and screen readers are told it is
    /// a password field holding only dots. [`TextField::text`] still reads
    /// the text, for the app.
    pub fn with_mask(self) -> Self {
        Self {
            masked: true,
            ..self
        }
    }

    /// Masks the text from the next draw on (`true`), as
    /// [`TextField::with_mask`] does, or shows it, for a field with a
    /// button that reveals its password.
    pub fn set_masked(&mut self, masked: bool) {
        self.masked = masked;
    }

    /// Lays the field out in the proportional font from the next draw on
    /// (`true`), or on the cell grid, for a widget whose field follows a
    /// style it draws in, such as a picker's boxed query.
    pub(crate) fn set_proportional_font(&mut self, proportional: bool) {
        self.monospace = !proportional;
    }

    // --------------------------------------------------------------------
    // Text
    // --------------------------------------------------------------------

    /// The text typed so far, without any input method composition.
    pub fn text(&self) -> &str {
        self.line.text()
    }

    /// Replaces the text with `text` (line breaks and other control
    /// characters left out), the caret at its end, nothing selected, undo
    /// forgotten.
    pub fn set_text(&mut self, text: &str) {
        self.line.set_text(text);
        self.preedit = None;
    }

    /// Types `text` at the caret over the selection, as a paste does
    /// (control characters left out, undoable): for text the app pastes
    /// itself, such as a terminal's bracketed paste or a middle click's
    /// primary selection.
    pub fn insert(&mut self, text: &str) -> TextFieldResponse {
        self.preedit = None;
        response_of(self.line.insert(text))
    }

    /// The selected part of the text as a byte range, or `None` when
    /// nothing is selected.
    pub fn selection(&self) -> Option<Range<usize>> {
        self.line.selection()
    }

    /// Selects the whole text, as a rename box does when it opens.
    pub fn select_all(&mut self) {
        self.line.select_all();
    }

    /// Selects the bytes `range` of the text, the caret at its end, as a
    /// rename box selecting a file's name without its extension does.
    /// Ignored when the range is out of the text or off a char boundary.
    pub fn select(&mut self, range: Range<usize>) {
        let text = self.line.text();
        if range.start > range.end
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            return;
        }
        self.line.move_to(range.start, false);
        self.line.move_to(range.end, true);
    }

    // --------------------------------------------------------------------
    // Focus
    // --------------------------------------------------------------------

    /// Makes the caret blink (`true`, the default) or show steady, as the
    /// user's system setting for caret blinking says.
    pub fn set_caret_blink(&mut self, blink: bool) {
        self.blink.set_enabled(blink);
    }

    /// The caret, as a byte offset into [`TextField::text`] on a char
    /// boundary, without any input method composition.
    pub fn caret(&self) -> usize {
        self.line.caret()
    }

    /// The caret's cell in the last frame, in physical pixels, for
    /// [`ImeFocus::follow`](crate::ImeFocus::follow) while the field is
    /// focused; `None` before the first frame.
    pub fn cursor_area(&self) -> Option<Rect> {
        self.layout.as_ref().map(|layout| layout.caret)
    }

    // --------------------------------------------------------------------
    // Input
    // --------------------------------------------------------------------

    /// Reacts to `key`, copying to and pasting from the context's
    /// clipboard and writing a new selection to its primary selection.
    /// Hand it the keys of the window while the field is focused.
    pub(crate) fn handle_key(&mut self, key: Key, cx: &mut EventCx<'_>) -> TextFieldResponse {
        let key = self.typed(key);
        let emacs = cx.key_scheme().emacs;
        let clipboard = cx.clipboard();
        let response = self.edit_by_key(key, emacs, clipboard);
        self.publish_primary(clipboard);
        response
    }

    /// The key the user typed when the field is handed `key`: text goes the
    /// way an arrow points, whichever side the window starts from.
    pub(crate) fn typed(&self, key: Key) -> Key {
        self.flip.key(key)
    }

    /// Carries out `key` as [`TextField::handle_key`] does, but for the
    /// primary selection, taking the Emacs keys where `emacs`.
    fn edit_by_key(
        &mut self,
        key: Key,
        emacs: bool,
        clipboard: &mut SystemClipboard,
    ) -> TextFieldResponse {
        if self.masked && is_copy_or_cut(key) {
            return TextFieldResponse::Handled;
        }
        let row = TextRow {
            end: self.line.text().len(),
            start: 0,
            wrapped: false,
        };
        // A mask reads left to right, whatever it hides.
        let by_sight = match self.masked {
            true => None,
            false => move_by_sight(&mut self.line, key, &row),
        };
        by_sight
            .or_else(|| edit_by_key(&mut self.line, key, emacs, clipboard))
            .map_or(TextFieldResponse::Ignored, response_of)
    }

    /// Reacts to an input method event: text being composed is shown
    /// underlined at the caret, and committed text is typed over the
    /// selection. [`TextFieldResponse::Ignored`] when nothing changed.
    pub(crate) fn handle_ime(&mut self, ime: &ImeInput) -> TextFieldResponse {
        let response = match Preedit::apply(&mut self.preedit, ime) {
            PreeditChange::Changed => TextFieldResponse::Handled,
            PreeditChange::Commit(text) => response_of(self.line.insert(&text)),
            PreeditChange::Unchanged => TextFieldResponse::Ignored,
        };
        // A masked field shows nothing being composed.
        if self.masked {
            self.preedit = None;
        }
        response
    }

    /// Reacts to pointer `input`: a left press in the field
    /// places the caret (extending the selection with Shift), two quick
    /// presses select a word and three the whole text, and moving with the
    /// button held selects; the pointer is a text beam over the field. On
    /// X11 and Wayland a selection made is written to the clipboard's
    /// primary selection once the button is let go, and a middle press pastes the
    /// primary selection where it lands, focused or not. A press outside
    /// the field is [`TextFieldResponse::Ignored`], for the app to move the
    /// focus.
    pub(crate) fn handle_pointer(
        &mut self,
        input: &Input,
        cx: &mut EventCx<'_>,
    ) -> TextFieldResponse {
        if let Some(held) = self.text_drag.follow(input) {
            match held {
                HeldText::Clicked(point) => {
                    self.line.move_to(self.offset_at(point), false);
                }
                HeldText::Dragged => self.text_drag.start(self.line.selected_text(), cx),
                HeldText::Held => {}
            }
            cx.request_redraw();
            return TextFieldResponse::Handled;
        }
        let response = match input {
            Input::PointerButton(button) => {
                self.pointer = Some(button.position);
                match (button.button, button.pressed) {
                    (PointerButton::Left, true) if self.over_clear(button.position) => {
                        self.set_text("");
                        TextFieldResponse::Changed
                    }
                    (PointerButton::Left, true) => match self.pointer_point() {
                        Some(point) => {
                            let shift = button.mods.contains(Mods::SHIFT);
                            self.press_at(point, clock::now(), shift, cx.can_drag_text())
                        }
                        None => TextFieldResponse::Ignored,
                    },
                    (PointerButton::Left, false) if self.dragging => {
                        self.dragging = false;
                        TextFieldResponse::Handled
                    }
                    (PointerButton::Middle, true) if HAS_PRIMARY_SELECTION => {
                        match self.pointer_point() {
                            Some(point) => self.paste_primary_at(point, cx.clipboard()),
                            None => TextFieldResponse::Ignored,
                        }
                    }
                    (
                        PointerButton::Back
                        | PointerButton::Forward
                        | PointerButton::Left
                        | PointerButton::Middle
                        | PointerButton::Other(_)
                        | PointerButton::Right,
                        _,
                    ) => TextFieldResponse::Ignored,
                }
            }
            Input::PointerLeft => {
                self.text_drag.land_at(None, cx);
                if self.pointer.is_some_and(|point| self.over_clear(point)) {
                    cx.request_redraw();
                }
                self.hover(None);
                TextFieldResponse::Ignored
            }
            Input::TextDropped(dropped) => match dropped.position {
                Some(point) if self.is_over(point) => self.take_drop(point, &dropped.text),
                Some(_) | None => TextFieldResponse::Ignored,
            },
            Input::PointerMoved(point) => {
                let landing = (cx.is_text_dragged_over() && self.is_over(*point))
                    .then(|| self.offset_at(*point));
                self.text_drag.land_at(landing, cx);
                // The clear button lights under the pointer.
                let was = self.pointer.is_some_and(|point| self.over_clear(point));
                if was != self.over_clear(*point) {
                    cx.request_redraw();
                }
                self.hover(Some(*point));
                self.drag_to(*point)
            }
            Input::KeyReleased(_)
            | Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::Key(_)
            | Input::Wheel(_) => TextFieldResponse::Ignored,
        };
        if !self.dragging {
            self.publish_primary(cx.clipboard());
        }
        if !matches!(response, TextFieldResponse::Ignored) {
            cx.request_redraw();
        }
        response
    }

    /// Writes the selection to `clipboard`'s primary selection when it is
    /// not the one last written, on platforms that have one; forgets the
    /// last one written when nothing is selected, so selecting it again
    /// writes it again.
    fn publish_primary(&mut self, clipboard: &mut SystemClipboard) {
        if !self.masked {
            publish_primary(&self.line, &mut self.primary_range, clipboard);
        }
    }

    /// A middle press at `point`: types `clipboard`'s primary selection at
    /// the character boundary nearest `point`, leaving any selection.
    fn paste_primary_at(
        &mut self,
        point: Point,
        clipboard: &mut SystemClipboard,
    ) -> TextFieldResponse {
        let Some(text) = clipboard.read_text(ClipboardKind::Primary) else {
            return TextFieldResponse::Handled;
        };
        self.line.move_to(self.offset_at(point), false);
        response_of(self.line.insert(&text))
    }

    /// Follows the pointer to `pointer` (`None` outside the window).
    fn hover(&mut self, pointer: Option<Point>) {
        self.pointer = pointer;
    }

    /// Whether `point` is on the clear button as last drawn.
    fn over_clear(&self, point: Point) -> bool {
        self.layout
            .as_ref()
            .and_then(|layout| layout.clear)
            .is_some_and(|clear| clear.contains(point))
    }

    /// Where the pointer is over the field as last drawn, or `None` when
    /// it is not.
    fn pointer_point(&self) -> Option<Point> {
        let area = self.layout.as_ref()?.area;
        self.pointer.filter(|&point| area.contains(point))
    }

    /// Whether `point` is over it as last drawn.
    fn is_over(&self, point: Point) -> bool {
        self.layout
            .as_ref()
            .is_some_and(|layout| layout.area.contains(point))
    }

    /// Takes `text`, dropped at `point`, where it landed, and selects it:
    /// its own selection is moved there, anything else is typed.
    fn take_drop(&mut self, point: Point, text: &str) -> TextFieldResponse {
        let mut offset = self.offset_at(point);
        let selection = self.line.selection();
        if self
            .text_drag
            .is_moved_by_drop(text, self.line.selected_text())
            && let Some(selection) = selection
        {
            if (selection.start..=selection.end).contains(&offset) {
                return TextFieldResponse::Handled;
            }
            self.line.delete_backward();
            if offset > selection.end {
                offset -= selection.len();
            }
        }
        self.line.move_to(offset, false);
        let response = response_of(self.line.insert(text));
        let end = self.line.caret();
        self.line.move_to(offset, false);
        self.line.move_to(end, true);
        response
    }

    /// A left press at `point` at `now`, with Shift held when `shift`: one
    /// on the selection is held to drag it where the desktop `can_drag`.
    fn press_at(
        &mut self,
        point: Point,
        now: Instant,
        shift: bool,
        can_drag: bool,
    ) -> TextFieldResponse {
        let Some(scale_factor) = self.layout.as_ref().map(|layout| layout.scale_factor) else {
            return TextFieldResponse::Ignored;
        };
        let clicks = Clicks::after(self.clicks, now, point, scale_factor);
        self.clicks = Some(clicks);
        let count = clicks.count;
        let offset = self.offset_at(point);
        let on_selection = !shift
            && count == 1
            && !self.masked
            && self
                .line
                .selection()
                .is_some_and(|range| range.contains(&offset));
        if self
            .text_drag
            .press(point, on_selection, scale_factor, can_drag)
        {
            return TextFieldResponse::Handled;
        }
        match count {
            1 => {
                self.line.move_to(offset, shift);
                self.dragging = true;
            }
            TRIPLE_CLICK => {
                self.line.select_all();
            }
            _ if self.masked => {
                self.line.select_all();
            }
            _ => {
                self.line.select_word_at(offset);
            }
        }
        TextFieldResponse::Handled
    }

    /// Extends the selection to `point` while a press is held.
    fn drag_to(&mut self, point: Point) -> TextFieldResponse {
        if !self.dragging {
            return TextFieldResponse::Ignored;
        }
        let offset = self.offset_at(point);
        if offset == self.line.caret() {
            return TextFieldResponse::Ignored;
        }
        self.line.move_to(offset, true);
        TextFieldResponse::Handled
    }

    /// Where the caret before `offset` would be across the window, as last
    /// drawn; `None` out of sight.
    fn x_of(&self, offset: usize) -> Option<f32> {
        let layout = self.layout.as_ref()?;
        let masked = self.masked_line();
        let line = masked.as_ref().unwrap_or(&self.line);
        let offset = match self.masked {
            true => masked_offset(self.line.text(), offset),
            false => offset,
        };
        let x = match &layout.glyphs {
            Some(shown) => shown.glyphs.caret_rect(offset).x,
            None => {
                let cells = line.cells_to(offset) as f32 - self.scroll as f32;
                layout.flip.x(layout.text.x + cells * layout.metrics.width)
            }
        };
        (layout.text.x..=layout.text.x + layout.text.width)
            .contains(&x)
            .then_some(x)
    }

    /// The char boundary of the text nearest `point`, as last drawn.
    fn offset_at(&self, point: Point) -> usize {
        let Some(layout) = &self.layout else {
            return self.line.caret();
        };
        let masked = self.masked_line();
        let line = masked.as_ref().unwrap_or(&self.line);
        let shown = match &layout.glyphs {
            Some(shown) => shown.line_offset(shown.glyphs.offset_at(point)),
            None => {
                let across = layout.flip.x(point.x) - layout.text.x;
                let cells = across / layout.metrics.width.max(1.0);
                line.offset_at_cells(cells + self.scroll as f32)
            }
        };
        match masked {
            Some(_) => unmasked_offset(self.line.text(), shown),
            None => shown,
        }
    }

    /// What a masked field shows in place of its line: a mask for each
    /// character, the caret and the selection on the same characters;
    /// `None` for a field that is not masked.
    fn masked_line(&self) -> Option<LineEdit> {
        if !self.masked {
            return None;
        }
        let text = self.line.text();
        let mut shown = LineEdit::with_text(&mask_of(text));
        let at = |offset: usize| masked_offset(text, offset);
        if let Some(anchor) = self.line.anchor() {
            shown.move_to(at(anchor), false);
        }
        shown.move_to(at(self.line.caret()), self.line.anchor().is_some());
        Some(shown)
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// Draws the text (or the placeholder), a composition, and the
    /// selection on the cell grid in `room`, a row tall, scrolled to keep
    /// the caret in sight. Returns the caret's cell.
    fn draw_cells(&mut self, frame: &mut Frame, room: Rect, theme: &Theme) -> Rect {
        let metrics = frame.cell_metrics();
        let masked = self.masked_line();
        let line_edit = masked.as_ref().unwrap_or(&self.line);
        let caret = line_edit.caret();
        let preedit_cells = self
            .preedit
            .as_ref()
            .map_or(0, |preedit| text::width(preedit.text()));
        let shown_caret = match &self.preedit {
            Some(preedit) => preedit.cells_to_caret(line_edit.text(), caret),
            None => line_edit.cells_to(caret),
        };
        let total = text::width(line_edit.text()) + preedit_cells;
        let cols = metrics.cols_in(room.width);
        self.scroll = scroll_to_caret(self.scroll, shown_caret, total, cols);
        let left = room.x - self.scroll as f32 * metrics.width;
        let cell_x = |cells: usize| left + cells as f32 * metrics.width;
        if line_edit.text().is_empty() && self.preedit.is_none() {
            let indent = (PLACEHOLDER_INDENT_SPACES * metrics.width).round();
            let placeholder =
                StyledText::plain(self.placeholder.as_str(), PLACEHOLDER_COLOR).with_ellipsis();
            frame.draw_text(
                &placeholder.fit(metrics.cols_in((room.width - indent).max(0.0))),
                Point::new(room.x + indent, room.y),
                room,
                theme,
            );
        } else {
            // A preedit moves the text after the caret: the selection is
            // left undrawn while one shows, since typing replaces it.
            if let (Some(range), None) = (line_edit.selection(), &self.preedit) {
                for cells in bidi::spans(line_edit.text(), &range) {
                    let start = cell_x(cells.start).max(room.x);
                    let end = cell_x(cells.end).min(room.x + room.width);
                    if end > start {
                        frame.fill_rect(
                            Rect::new(start, room.y, end - start, room.height),
                            theme.selection,
                        );
                    }
                }
            }
            let (before, after) = line_edit.text().split_at(caret);
            let mut line = StyledText::plain(before, TEXT_COLOR);
            if let Some(preedit) = &self.preedit {
                line.push(Span::new(preedit.text(), TEXT_COLOR).underlined());
            }
            line.push(Span::new(after, TEXT_COLOR));
            frame.draw_text(&line, Point::new(left, room.y), room, theme);
        }
        Rect::new(cell_x(shown_caret), room.y, metrics.width, metrics.height)
    }

    /// Draws a search field's magnifying glass at the left of `room` and
    /// its clear button at the right while it holds text, the status left
    /// of it while it holds text, or the hint at the right while it is
    /// empty and unfocused, and returns the room left for the text and
    /// where the clear button went.
    fn draw_adornments(
        &self,
        frame: &mut Frame,
        room: Rect,
        theme: &Theme,
    ) -> (Rect, Option<Rect>) {
        let gap = (ADORNMENT_GAP_SPACES * label_space(frame, theme)).round();
        let side = (room.height * ICON_SHARE).round();
        let top = (room.y + (room.height - side) / 2.0).round();
        let mut room = room;
        if self.search {
            if let Some(icon) = search_icon() {
                frame.draw_icon(icon, Rect::new(room.x, top, side, side), theme.muted);
            }
            room.x += side + gap;
            room.width = (room.width - side - gap).max(0.0);
        }
        let empty = self.line.text().is_empty() && self.preedit.is_none();
        let mut clear = None;
        if self.search && !empty {
            let square = Rect::new(room.x + room.width - side, top, side, side);
            let scale_factor = frame.scale_factor();
            let lit = self.pointer.is_some_and(|point| square.contains(point));
            let state = Interaction {
                hover: f32::from(u8::from(lit)),
                ..Interaction::default()
            };
            frame.draw_look(square, &theme.look(LookRole::Quiet, state, scale_factor));
            let color = match lit {
                true => theme.foreground,
                false => theme.muted,
            };
            for stroke in Icon::Close.strokes(square, CLEAR_CROSS, CLEAR_STROKE, scale_factor) {
                frame.fill_rect_over_text(stroke, color);
            }
            room.width = (room.width - side - gap).max(0.0);
            clear = Some(square);
        }
        let end = match empty {
            true if !self.focused => self.hint.as_str(),
            true => "",
            false => self.status.as_str(),
        };
        if !end.is_empty() {
            let width = label_width(frame, theme, end).ceil();
            if width + gap < room.width {
                let at = Point::new(room.x + room.width - width, room.y);
                draw_label(frame, theme, end, at, theme.muted);
                room.width -= width + gap;
            }
        }
        (room, clear)
    }

    /// Draws the text (or the placeholder), a composition, and the
    /// selection in the proportional font in `room`, a row tall, scrolled
    /// to keep the caret in sight. Returns the caret's cell-wide area and
    /// where the glyphs landed, `None` while the placeholder shows.
    fn draw_proportional(
        &mut self,
        frame: &mut Frame,
        room: Rect,
        theme: &Theme,
    ) -> (Rect, Option<ShownLine>) {
        let metrics = frame.cell_metrics();
        let masked = self.masked_line();
        let line_edit = masked.as_ref().unwrap_or(&self.line);
        let text = line_edit.text();
        if text.is_empty() && self.preedit.is_none() {
            self.scroll_x = 0.0;
            let space = frame.label_space_in(LabelFont::Proportional);
            let indent = (PLACEHOLDER_INDENT_SPACES * space).round();
            let placeholder =
                StyledText::plain(self.placeholder.as_str(), PLACEHOLDER_COLOR).with_ellipsis();
            let room_left = (room.width - indent).max(0.0);
            let placeholder = styled_paragraph(&fit_proportional(frame, &placeholder, room_left));
            // A pixel to spare, so rounding never wraps its last word.
            let width = frame.paragraph_width(&placeholder).ceil() + 1.0;
            frame.clipped(room, |frame| {
                frame.draw_paragraph(
                    &placeholder,
                    Rect::new(room.x + indent, room.y, width, room.height),
                    theme,
                );
            });
            let caret = Rect::new(room.x, room.y, metrics.width, metrics.height);
            return (caret, None);
        }
        let caret = line_edit.caret();
        let (before, after) = text.split_at(caret);
        let mut paragraph = Paragraph::plain(before, TEXT_COLOR);
        if let Some(preedit) = &self.preedit {
            paragraph = paragraph.with(Span::new(preedit.text(), TEXT_COLOR).underlined());
        }
        let paragraph = paragraph.with(Span::new(after, TEXT_COLOR));
        let preedit = self
            .preedit
            .as_ref()
            .map(|preedit| caret..caret + preedit.text().len());
        let shown_caret = match &self.preedit {
            Some(preedit) => caret + preedit.caret().unwrap_or(preedit.text().len()),
            None => caret,
        };
        let shown_len = text.len() + preedit.as_ref().map_or(0, ExactSizeIterator::len);
        // Shaped once per edit and kept in the fonts: this layout and the
        // drawing below share the shape.
        let unplaced = frame.paragraph_layout(
            &paragraph,
            Rect::new(0.0, 0.0, UNWRAPPED_WIDTH, room.height),
        );
        // Where the glyphs start and end: a line that starts right to left
        // sits against the right of the width it was shaped in.
        let (start, end) = unplaced
            .range_rects(0..shown_len)
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(start, end), rect| {
                (start.min(rect.x), end.max(rect.x + rect.width))
            });
        let start = if start.is_finite() { start } else { 0.0 };
        let total = (end - start).max(0.0);
        let caret_x = unplaced.caret_rect(shown_caret).x - start;
        let caret_width = logical(CARET_WIDTH, frame.scale_factor());
        self.scroll_x = scroll_x_to_caret(self.scroll_x, caret_x, caret_width, total, room.width);
        let left = room.x - self.scroll_x - start;
        // A preedit moves the text after the caret: the selection is left
        // undrawn while one shows, since typing replaces it.
        if let (Some(range), None) = (line_edit.selection(), &preedit) {
            for rect in unplaced.range_rects(range) {
                let rect = Rect::new(left + rect.x, room.y, rect.width, room.height);
                if let Some(rect) = rect.intersection(&room) {
                    frame.fill_rect(rect, theme.selection);
                }
            }
        }
        let mut glyphs = ParagraphLayout::default();
        frame.clipped(room, |frame| {
            glyphs = frame.draw_paragraph(
                &paragraph,
                Rect::new(left, room.y, UNWRAPPED_WIDTH, room.height),
                theme,
            );
        });
        let caret_area = Rect::new(
            room.x + caret_x - self.scroll_x,
            room.y,
            metrics.width,
            metrics.height,
        );
        (caret_area, Some(ShownLine { glyphs, preedit }))
    }

    /// Describes the field as last drawn to screen readers as `id`: a text
    /// input named by its label, with its text as value and one text run
    /// (`id`'s first child), its placeholder, and the selection or caret as
    /// its text selection. Nothing before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(layout) = &self.layout else {
            return;
        };
        let masked = self.masked.then(|| mask_of(self.line.text()));
        let text = masked.as_deref().unwrap_or(self.line.text());
        let shown = |offset: usize| match self.masked {
            true => masked_offset(self.line.text(), offset),
            false => offset,
        };
        let runs = self.text_runs(id, text);
        let mut input = Node::new(match self.masked {
            true => Role::PasswordInput,
            false => Role::TextInput,
        });
        input.set_value(text);
        if let Some(label) = &self.label {
            input.set_label(label.as_str());
        }
        if !self.placeholder.is_empty() {
            input.set_placeholder(self.placeholder.as_str());
        }
        if !self.status.is_empty() && !self.line.text().is_empty() {
            input.set_description(self.status.as_str());
        }
        let caret = self.line.caret();
        let anchor = shown(self.line.anchor().unwrap_or(caret));
        input.set_text_selection(runs.selection(anchor, shown(caret)));
        input.add_action(Action::SetTextSelection);
        input.add_action(Action::SetValue);
        frame.enter_access(id, layout.area, input);
        runs.describe(
            frame,
            |_| layout.text,
            |_, range| match &layout.glyphs {
                Some(glyphs) => Some(glyphs.extent(range)),
                None => {
                    let left = layout.text.x - self.scroll as f32 * layout.metrics.width;
                    let edge = |offset| {
                        let cells = bidi::cells_to(text, offset) as f32;
                        layout.flip.x(left + cells * layout.metrics.width)
                    };
                    Some((edge(range.start), edge(range.end)))
                }
            },
        );
        frame.leave_access();
    }

    /// Does what a screen reader's `action` asks of the field, described as
    /// `id`: puts the caret or the selection somewhere, or replaces the
    /// text.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> TextFieldResponse {
        match action {
            AccessAction::SelectText(selection) => {
                let masked = self.masked.then(|| mask_of(self.line.text()));
                let text = masked.as_deref().unwrap_or(self.line.text());
                let Some((anchor, focus)) = self.text_runs(id, text).offsets(selection) else {
                    return TextFieldResponse::Ignored;
                };
                let own = |offset| match self.masked {
                    true => unmasked_offset(self.line.text(), offset),
                    false => offset,
                };
                let (anchor, focus) = (own(anchor), own(focus));
                self.line.move_to(anchor, false);
                self.line.move_to(focus, true);
                self.blink.reset(clock::now());
                TextFieldResponse::Handled
            }
            AccessAction::SetText(value) if value.id == id => {
                self.line.select_all();
                response_of(self.line.insert(&value.text))
            }
            AccessAction::Click(_)
            | AccessAction::Decrement(_)
            | AccessAction::Focus(_)
            | AccessAction::Increment(_)
            | AccessAction::SetText(_) => TextFieldResponse::Ignored,
        }
    }

    /// `text`, what the field described as `id` shows, for screen readers.
    fn text_runs<'b>(&self, id: FocusId, text: &'b str) -> TextRuns<'b> {
        let line = TextLine {
            index: 0,
            range: 0..text.len(),
        };
        TextRuns::new(id, text, vec![line])
    }
}

impl Widget for TextField {
    type Output = ();
    type Response = TextFieldResponse;

    /// A text beam over the field, and wherever a press made in it is
    /// held, selecting.
    fn cursor_at(&self, point: Point) -> Option<CursorIcon> {
        let area = self.layout.as_ref()?.area;
        if !self.dragging && self.over_clear(point) {
            return Some(CursorIcon::Default);
        }
        (self.dragging || area.contains(point)).then_some(CursorIcon::Text)
    }

    /// Reacts to `input`: keys edit the text, as the module documentation
    /// lists, copying to and pasting from the context's clipboard; input
    /// method text is composed at the caret and typed once committed; the
    /// pointer places the caret, selects, and pastes the primary selection
    /// on a middle click. Hand it keys and input method text only while the field has
    /// the keyboard. Asks for a redraw whenever it used the input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> TextFieldResponse {
        if matches!(
            input,
            Input::Ime(_) | Input::Key(_) | Input::PointerButton(_)
        ) {
            self.blink.reset(clock::now());
        }
        let response = match input {
            Input::Ime(ime) => self.handle_ime(ime),
            Input::Key(key) => self.handle_key(*key, cx),
            Input::KeyReleased(_)
            | Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::TextDropped(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::PointerButton(_)
            | Input::PointerLeft
            | Input::PointerMoved(_)
            | Input::Wheel(_) => return self.handle_pointer(input, cx),
        };
        if !matches!(response, TextFieldResponse::Ignored) {
            cx.request_redraw();
        }
        response
    }

    /// Draws the field in `area` (its text on one row, centered down
    /// `area`) in `theme`'s colors, scrolled sideways to keep the caret in
    /// sight.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let metrics = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        let room = match self.framed {
            true => draw_frame(frame, area, (self.focused, !self.borderless), theme),
            false => area,
        };
        let y = (room.y + (room.height - metrics.height) / 2.0).round();
        let room = Rect::new(room.x, y, room.width, metrics.height);
        let (room, clear) = self.draw_adornments(frame, room, theme);
        self.flip = Flip::unturned(frame, area);
        let flip = match self.monospace {
            true => Flip::unturned(frame, room),
            false => Flip::default(),
        };
        let (caret_area, glyphs) = match self.monospace {
            true => {
                let caret = flip.drawn(frame, |frame| self.draw_cells(frame, room, theme));
                (flip.caret(caret, logical(CARET_WIDTH, scale_factor)), None)
            }
            false => self.draw_proportional(frame, room, theme),
        };
        self.layout = Some(FieldLayout {
            area,
            caret: caret_area,
            clear,
            flip,
            glyphs,
            metrics,
            scale_factor,
            text: room,
        });
        self.text_drag
            .note_drawn(self.line.selection().is_some(), theme);
        if let Some(x) = self.text_drag.landing().and_then(|at| self.x_of(at)) {
            let width = logical(CARET_WIDTH, scale_factor);
            frame.fill_rect_over_text(Rect::new(x, room.y, width, room.height), theme.accent);
        }
        let caret_shown = self
            .preedit
            .as_ref()
            .is_none_or(|preedit| preedit.caret_cells().is_some());
        self.blink.set_interval(theme.motion.caret_blink);
        if self.focused
            && caret_shown
            && self.blink.is_visible(clock::now())
            && caret_area.x < room.x + room.width
        {
            let width = logical(CARET_WIDTH, scale_factor);
            frame.fill_rect_over_text(
                Rect::new(caret_area.x, room.y, width, room.height),
                theme.cursor,
            );
        }
    }

    /// Tells the field whether it has the keyboard: it draws its caret
    /// (and an accent frame) only then. A field losing the focus drops a
    /// preedit.
    fn set_focused(&mut self, focused: bool) {
        if focused && !self.focused {
            self.blink.reset(clock::now());
        }
        self.focused = focused;
        if !focused {
            self.preedit = None;
            self.dragging = false;
            self.text_drag.release();
        }
    }

    /// Whether the app said the field has the keyboard.
    fn is_focused(&self) -> bool {
        self.focused
    }

    /// Asks for the redraw that next shows or hides the caret while the
    /// field is focused, returning when it is due; `None` while it shows
    /// steady (unfocused, or idle long enough to rest). Call it from
    /// [`Application::about_to_wait`](crate::Application::about_to_wait):
    /// the caret of a field whose app never does shows steady.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        if !self.focused {
            return None;
        }
        self.blink.drive();
        let next = self.blink.next_frame(clock::now())?;
        cx.request_redraw_at(next);
        Some(next)
    }
}

impl Control for TextField {
    type Props<'a> = TextFieldProps<'a>;
    type Value = String;

    /// Takes the text, the placeholder, and the name from `props`. A text
    /// other than the field's replaces it as [`TextField::set_text`] does;
    /// the same text keeps the caret, the selection, the scroll, and any
    /// composition.
    fn sync(&mut self, props: TextFieldProps<'_>) {
        if self.line.text() != props.text {
            self.set_text(props.text);
        }
        if self.label.as_deref() != props.label {
            self.label = props.label.map(str::to_owned);
        }
        if self.placeholder != props.placeholder {
            props.placeholder.clone_into(&mut self.placeholder);
        }
    }

    /// One row, plus the frame when it has one, whatever the width.
    fn measure(&self, _width: f32, cx: &MeasureCx) -> f32 {
        match self.framed {
            true => framed_height(cx.cell.height, cx.scale_factor),
            false => cx.cell.height,
        }
    }

    /// The text the user changed it to.
    fn changed(&self, response: TextFieldResponse) -> Option<String> {
        match response {
            TextFieldResponse::Changed => Some(self.text().to_owned()),
            TextFieldResponse::Handled | TextFieldResponse::Ignored => None,
        }
    }
}

impl Response for TextFieldResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// Clicks Implementations
// ========================================================================

impl Clicks {
    /// A left press at `point` at `now` after the press `last`, on a
    /// display scaled by `scale_factor`: one more of a run of quick presses
    /// on one spot, up to a triple click, or the first of a new run.
    pub(super) fn after(last: Option<Self>, now: Instant, point: Point, scale_factor: f64) -> Self {
        let count = match last {
            Some(clicks)
                if clicks.count < TRIPLE_CLICK
                    && is_double_click(Some(clicks.at), now, point, scale_factor) =>
            {
                clicks.count + 1
            }
            Some(_) | None => 1,
        };
        Self {
            at: (now, point),
            count,
        }
    }
}

// ========================================================================
// ShownLine Implementations
// ========================================================================

impl ShownLine {
    /// The offset into the field's text of `offset` into the shown text:
    /// the same before the composition, moved back past it after, and the
    /// caret's inside it.
    fn line_offset(&self, offset: usize) -> usize {
        match &self.preedit {
            Some(preedit) if offset >= preedit.end => offset - preedit.len(),
            Some(preedit) if offset > preedit.start => preedit.start,
            Some(_) | None => offset,
        }
    }

    /// The offset into the shown text of `offset` into the field's text:
    /// moved past the composition after it.
    fn shown_offset(&self, offset: usize) -> usize {
        match &self.preedit {
            Some(preedit) if offset > preedit.start => offset + preedit.len(),
            Some(_) | None => offset,
        }
    }

    /// Where the character `range` of the field's text starts and ends
    /// across the window.
    fn extent(&self, range: Range<usize>) -> (f32, f32) {
        // Placed by its end, so a character just after the composition is
        // placed after it too.
        let end = self.shown_offset(range.end);
        let shown = end - range.len()..end;
        self.glyphs.extent_on(0, shown).unwrap_or_default()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Carries out `key` on `line` as every text field does (typing, deleting,
/// the motions along a line, copy, cut, paste, undo, and redo through
/// `clipboard`, and the Emacs keys where `emacs`, a count from `M-` and
/// digits running the next key that many times), or `None` when it is no
/// such key.
pub(super) fn edit_by_key(
    line: &mut LineEdit,
    key: Key,
    emacs: bool,
    clipboard: &mut SystemClipboard,
) -> Option<Edit> {
    if !emacs {
        return edit_once(line, key, emacs, clipboard);
    }
    if let Some(edit) = emacs_state_key(line, key, clipboard) {
        return Some(edit);
    }
    let mut done = None;
    for _ in 0..line.take_count() {
        let edit = edit_once(line, key, emacs, clipboard)?;
        done = Some(match (done, edit) {
            (Some(Edit::Changed), _) | (_, Edit::Changed) => Edit::Changed,
            _ => Edit::Moved,
        });
    }
    done
}

/// Carries out `key` when it is one of the Emacs keys that change how the
/// next keys act rather than the text: a count's digit (`M-1`), the mark
/// (`C-SPC`), `C-g` dropping them, `C-x C-x`, and `M-w` copying the
/// region; `None` for any other key.
fn emacs_state_key(line: &mut LineEdit, key: Key, clipboard: &mut SystemClipboard) -> Option<Edit> {
    let ctrl = key.mods == Mods::CTRL;
    let alt = key.mods == Mods::ALT;
    if line.take_prefix() && ctrl && key.code == KeyCode::Char('x') {
        return Some(line.exchange_mark());
    }
    match key.code {
        KeyCode::Char(digit) if alt && digit.is_ascii_digit() => {
            line.add_count_digit(digit.to_digit(DIGIT_RADIX).unwrap_or(0));
            Some(Edit::Moved)
        }
        KeyCode::Char(' ') if ctrl => Some(line.set_mark()),
        KeyCode::Char('g') if ctrl => line.drop_region().then_some(Edit::Moved),
        // With the region active, `C-x` waits for `C-x`; otherwise it is
        // the platform's cut.
        KeyCode::Char('x') if ctrl && line.is_marking() => {
            line.start_prefix();
            Some(Edit::Moved)
        }
        KeyCode::Char('w') if alt => {
            if let Some(copied) = line.copy_region() {
                // Kept in the process when the system refuses it.
                let _ = clipboard.write_text(ClipboardKind::Clipboard, &copied);
            }
            Some(Edit::Moved)
        }
        _ => None,
    }
}

/// Moves the caret of `line`, in the row `row`, the way the arrow `key`
/// points, a character or a word, where right-to-left text makes that
/// another way than the text goes on; `None` for any other key or line.
pub(super) fn move_by_sight(line: &mut LineEdit, key: Key, row: &TextRow) -> Option<Edit> {
    let to_right = match key.code {
        KeyCode::Left => false,
        KeyCode::Right => true,
        _ => return None,
    };
    let shift = key.mods.contains(Mods::SHIFT);
    if is_word_motion(key.mods) {
        return line.move_word_by_sight(to_right, shift, row);
    }
    let is_plain = key.mods == Mods::NONE || key.mods == Mods::SHIFT;
    is_plain.then(|| line.move_by_sight(to_right, shift || line.is_marking(), row))?
}

/// Carries out `key` once on `line`, as [`edit_by_key`] does, the motions
/// growing the selection while the region is active.
fn edit_once(
    line: &mut LineEdit,
    key: Key,
    emacs: bool,
    clipboard: &mut SystemClipboard,
) -> Option<Edit> {
    let mods = key.mods;
    let plain = mods == Mods::NONE;
    let shift = mods == Mods::SHIFT;
    let ctrl = mods == Mods::CTRL;
    let alt = mods == Mods::ALT;
    // The Emacs keys only for an app that takes them.
    let emacs_ctrl = emacs && ctrl;
    let emacs_alt = emacs && alt;
    let primary = mods == Mods::PRIMARY;
    // A shifted punctuation key may come with Shift held or not.
    let emacs_alt_char = emacs && (alt || mods == Mods::ALT | Mods::SHIFT);
    let emacs_ctrl_char = emacs && (ctrl || mods == Mods::CTRL | Mods::SHIFT);
    let marking = line.is_marking();
    let grow = shift || marking;
    let edit = match key.code {
        KeyCode::Char(c) if plain => line.type_char(c),
        // The Emacs keys first: on Linux and Windows the primary
        // modifier is Ctrl, and these win where the app takes them.
        KeyCode::Char('a') if emacs_ctrl => line.move_to(0, marking),
        KeyCode::Char('b') if emacs_ctrl => line.move_left(marking),
        KeyCode::Char('d') if emacs_ctrl => line.delete_forward(),
        KeyCode::Char('e') if emacs_ctrl => line.move_to(line.text().len(), marking),
        KeyCode::Char('f') if emacs_ctrl => line.move_right(marking),
        KeyCode::Char('h') if emacs_ctrl => line.delete_backward(),
        KeyCode::Char('k') if emacs_ctrl => line.kill_to_end(),
        KeyCode::Char('t') if emacs_ctrl => line.transpose_chars(),
        KeyCode::Char('u') if emacs_ctrl => line.kill_to_start(),
        KeyCode::Char('w') if emacs_ctrl => line.kill_word_backward(),
        KeyCode::Char('y') if emacs_ctrl => line.yank(),
        KeyCode::Char('b') if emacs_alt => line.move_word_left(marking),
        KeyCode::Char('d') if emacs_alt => line.kill_word_forward(),
        KeyCode::Char('f') if emacs_alt => line.move_word_right(marking),
        KeyCode::Char('y') if emacs_alt => line.yank_pop(),
        KeyCode::Char('t') if emacs_alt => line.transpose_words(),
        KeyCode::Char('u') if emacs_alt => line.change_case(Case::Upper),
        KeyCode::Char('l') if emacs_alt => line.change_case(Case::Lower),
        KeyCode::Char('c') if emacs_alt => line.change_case(Case::Capitalize),
        KeyCode::Char('m') if emacs_alt => line.move_to_indentation(marking),
        KeyCode::Char('<') if emacs_alt_char => line.move_to(0, marking),
        KeyCode::Char('>') if emacs_alt_char => line.move_to(line.text().len(), marking),
        KeyCode::Char(' ') if emacs_alt => line.just_one_space(),
        KeyCode::Char('/' | '_') if emacs_ctrl_char => line.undo(),
        KeyCode::Char('a') if primary => line.select_all(),
        KeyCode::Char('c') if primary => copy(line, clipboard),
        KeyCode::Char('v') if primary => paste(line, clipboard),
        KeyCode::Char('x') if primary => cut(line, clipboard),
        KeyCode::Char('z') if primary => line.undo(),
        KeyCode::Char('z') if mods == Mods::PRIMARY | Mods::SHIFT => line.redo(),
        KeyCode::Insert if ctrl => copy(line, clipboard),
        KeyCode::Insert if shift => paste(line, clipboard),
        KeyCode::Backspace if plain => line.delete_backward(),
        KeyCode::Backspace if ctrl || alt => line.kill_word_backward(),
        KeyCode::Delete if plain => line.delete_forward(),
        KeyCode::Home if plain || shift => line.move_to(0, grow),
        KeyCode::End if plain || shift => line.move_to(line.text().len(), grow),
        KeyCode::Left if plain || shift => line.move_left(grow),
        KeyCode::Right if plain || shift => line.move_right(grow),
        KeyCode::Left if is_word_motion(mods) => line.move_word_left(mods.contains(Mods::SHIFT)),
        KeyCode::Right if is_word_motion(mods) => line.move_word_right(mods.contains(Mods::SHIFT)),
        KeyCode::Backspace
        | KeyCode::Char(_)
        | KeyCode::Delete
        | KeyCode::Down
        | KeyCode::End
        | KeyCode::Enter
        | KeyCode::Esc
        | KeyCode::F(_)
        | KeyCode::Home
        | KeyCode::Insert
        | KeyCode::Left
        | KeyCode::PageDown
        | KeyCode::PageUp
        | KeyCode::Right
        | KeyCode::Tab
        | KeyCode::Up => return None,
    };
    Some(edit)
}

/// Whether `key` copies or cuts the selection to the clipboard, which a
/// masked field refuses.
fn is_copy_or_cut(key: Key) -> bool {
    let chord = matches!(key.code, KeyCode::Char('c' | 'x')) && key.mods == Mods::PRIMARY;
    chord || (key.code == KeyCode::Insert && key.mods == Mods::CTRL)
}

/// What a masked field shows for `text`: a mask for each character.
fn mask_of(text: &str) -> String {
    iter::repeat_n(MASK, text.chars().count()).collect()
}

/// Where `offset` into `text` falls in [`mask_of`] `text`.
fn masked_offset(text: &str, offset: usize) -> usize {
    text[..offset].chars().count() * MASK.len_utf8()
}

/// Where `shown`, an offset into [`mask_of`] `text`, falls in `text`.
fn unmasked_offset(text: &str, shown: usize) -> usize {
    text.char_indices()
        .nth(shown / MASK.len_utf8())
        .map_or(text.len(), |(offset, _)| offset)
}

/// Writes `line`'s selection to `clipboard`'s primary selection when it is
/// not `last`, the one last written, on platforms that have one; forgets
/// the last one written when nothing is selected, so selecting it again
/// writes it again.
pub(super) fn publish_primary(
    line: &LineEdit,
    last: &mut Option<Range<usize>>,
    clipboard: &mut SystemClipboard,
) {
    let selection = line.selection();
    if !HAS_PRIMARY_SELECTION || selection == *last {
        return;
    }
    if let Some(text) = line.selected_text() {
        // Kept in the process when the system refuses it.
        let _ = clipboard.write_text(ClipboardKind::Primary, text);
    }
    *last = selection;
}

/// Copies `line`'s selection to `clipboard`.
fn copy(line: &LineEdit, clipboard: &mut SystemClipboard) -> Edit {
    if let Some(text) = line.selected_text() {
        // Kept in the process when the system refuses it.
        let _ = clipboard.write_text(ClipboardKind::Clipboard, text);
    }
    Edit::Moved
}

/// Copies `line`'s selection to `clipboard` and deletes it.
fn cut(line: &mut LineEdit, clipboard: &mut SystemClipboard) -> Edit {
    copy(line, clipboard);
    match line.selection() {
        Some(_) => line.delete_backward(),
        None => Edit::Moved,
    }
}

/// Types the text on `clipboard` over `line`'s selection.
fn paste(line: &mut LineEdit, clipboard: &mut SystemClipboard) -> Edit {
    match clipboard.read_text(ClipboardKind::Clipboard) {
        Some(text) => line.insert(&text),
        None => Edit::Moved,
    }
}

/// How tall a framed field is for text `line` pixels high on a display
/// scaled by `scale_factor`: the line, its border and padding above and
/// below. A box drawn as a field (a picker's query) takes it too.
pub(crate) fn framed_height(line: f32, scale_factor: f64) -> f32 {
    let frame = logical(BORDER, scale_factor) + logical(PADDING_Y, scale_factor);
    (line + 2.0 * frame).round()
}

/// Draws a field's frame filling `area`: the background and, when
/// `bordered`, a border, accent while `focused`. Returns the room inside it
/// for the text, the border's room and a blank cell in from each side, the
/// whole height, bordered or not.
pub(crate) fn draw_frame(
    frame: &mut Frame,
    area: Rect,
    (focused, bordered): (bool, bool),
    theme: &Theme,
) -> Rect {
    let scale_factor = frame.scale_factor();
    let border = logical(BORDER, scale_factor);
    let color = match focused {
        true => theme.accent,
        false => theme.border,
    };
    let style = BoxStyle {
        border: bordered.then(|| Border {
            color: Rgba::from(color),
            width: border,
        }),
        ..theme.shape.highlight(theme.background, scale_factor)
    };
    frame.draw_box(area, &style);
    let inset = frame_inset_x(label_space(frame, theme), scale_factor);
    Rect::new(
        area.x + inset,
        area.y,
        (area.width - 2.0 * inset).max(0.0),
        area.height,
    )
}

/// How far a framed field's or area's text sits inside its left and right
/// edges, its padding in [`label_space`] units of `space` pixels: the
/// border and a unit of padding.
pub(super) fn frame_inset_x(space: f32, scale_factor: f64) -> f32 {
    logical(BORDER, scale_factor) + (PADDING_SPACES * space).round()
}

/// Whether `mods` move by words with Left and Right: Ctrl (Alt on macOS,
/// as Option), with or without Shift.
fn is_word_motion(mods: Mods) -> bool {
    let word = match cfg!(target_os = "macos") {
        true => Mods::ALT,
        false => Mods::CTRL,
    };
    mods == word || mods == word | Mods::SHIFT
}

/// The response to an edit of the text.
fn response_of(edit: Edit) -> TextFieldResponse {
    match edit {
        Edit::Changed => TextFieldResponse::Changed,
        Edit::Moved => TextFieldResponse::Handled,
    }
}

/// The first cell in sight of a line `total` cells long in `cols` cells,
/// scrolled from `scroll` only as far as keeps the caret's cell `caret`
/// in sight, and no further right than leaves room for the caret after
/// the last character.
pub(super) fn scroll_to_caret(scroll: usize, caret: usize, total: usize, cols: usize) -> usize {
    if cols == 0 {
        return caret;
    }
    let scroll = scroll.min((total + 1).saturating_sub(cols));
    scroll_to_show(scroll, caret, cols)
}

/// How far a line `total` pixels wide is scrolled out of sight to the left
/// in `room` pixels, scrolled from `scroll` only as far as keeps a caret
/// `caret_width` wide at `caret` in sight, and no further right than leaves
/// room for the caret after the last glyph.
pub(super) fn scroll_x_to_caret(
    scroll: f32,
    caret: f32,
    caret_width: f32,
    total: f32,
    room: f32,
) -> f32 {
    let scroll = scroll.min((total + caret_width - room).max(0.0));
    let scroll = match (caret < scroll, caret + caret_width > scroll + room) {
        (true, _) => caret,
        (false, true) => caret + caret_width - room,
        (false, false) => scroll,
    };
    scroll.max(0.0)
}

/// The search field's magnifying glass, parsed once.
pub(crate) fn search_icon() -> Option<&'static Svg> {
    static ICON: OnceLock<Option<Svg>> = OnceLock::new();
    ICON.get_or_init(|| Svg::parse(SEARCH_ICON.as_bytes()).ok())
        .as_ref()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::app::access::find_node;
    use crate::app::context::WindowAction;
    use crate::app::offscreen;
    use crate::base::color::Rgba;
    use crate::base::key::parse_key;
    use crate::base::theme::Shape;
    use crate::input::event::{ButtonInput, Composition, TextInput};
    use crate::testing::{TestWindow, drawn_text};

    /// A field holding `text` as if drawn 10 cells wide of 10 by 20
    /// pixels at the window's top left corner, scrolled to its start.
    fn drawn(text: &str) -> TextField {
        let mut field = TextField::with_text(text);
        let room = Rect::new(0.0, 0.0, 100.0, 20.0);
        field.layout = Some(FieldLayout {
            area: room,
            caret: room,
            clear: None,
            flip: Flip::default(),
            glyphs: None,
            metrics: CellMetrics {
                baseline: 15.0,
                height: 20.0,
                width: 10.0,
            },
            scale_factor: 1.0,
            text: room,
        });
        field
    }

    /// Hands `field` each key of `specs`, returning the last response.
    fn keys(field: &mut TextField, window: &mut TestWindow, specs: &[&str]) -> TextFieldResponse {
        let mut last = TextFieldResponse::Ignored;
        for spec in specs {
            last = field.handle_key(parse_key(spec).expect("a valid key"), &mut window.cx());
        }
        last
    }

    /// The primary modifier with `c`: Ctrl+`c`, or Cmd+`c` on macOS.
    fn primary(c: char) -> Key {
        Key::new(KeyCode::Char(c), Mods::PRIMARY)
    }

    #[test]
    fn test_shift_selects_and_copy_cut_and_paste_go_through_the_clipboard() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = TextField::with_text("report.txt");
        keys(
            &mut field,
            &mut window,
            &["<home>", "S-<right>", "S-<right>"],
        );
        assert_eq!(field.selection(), Some(0..2));
        assert_eq!(
            field.handle_key(primary('c'), &mut window.cx()),
            TextFieldResponse::Handled
        );
        assert_eq!(field.text(), "report.txt", "a copy changes nothing");
        assert_eq!(
            field.handle_key(primary('x'), &mut window.cx()),
            TextFieldResponse::Changed
        );
        assert_eq!(field.text(), "port.txt");
        keys(&mut field, &mut window, &["<end>"]);
        field.handle_key(primary('v'), &mut window.cx());
        assert_eq!(field.text(), "port.txtre");
        field.handle_key(primary('z'), &mut window.cx());
        assert_eq!(field.text(), "port.txt", "undo takes the paste back");
    }

    #[test]
    fn test_a_new_selection_goes_to_the_primary_selection_and_stays_after_it_is_dropped() {
        if !HAS_PRIMARY_SELECTION {
            return;
        }
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = TextField::with_text("report.txt");
        keys(
            &mut field,
            &mut window,
            &["S-<left>", "S-<left>", "S-<left>"],
        );
        assert_eq!(
            window
                .clipboard()
                .read_text(ClipboardKind::Primary)
                .as_deref(),
            Some("txt")
        );
        assert_eq!(
            window.clipboard().read_text(ClipboardKind::Clipboard),
            None,
            "never the clipboard"
        );
        window
            .clipboard()
            .write_text(ClipboardKind::Primary, "another app")
            .ok();
        keys(&mut field, &mut window, &["<right>"]);
        assert_eq!(
            window
                .clipboard()
                .read_text(ClipboardKind::Primary)
                .as_deref(),
            Some("another app"),
            "dropping the selection writes nothing"
        );
        keys(&mut field, &mut window, &["S-<home>"]);
        assert_eq!(
            window
                .clipboard()
                .read_text(ClipboardKind::Primary)
                .as_deref(),
            Some("report.txt")
        );
    }

    #[test]
    fn test_a_middle_click_pastes_the_primary_selection_where_it_lands() {
        let mut window = TestWindow::keyboard_first(400, 300);
        window
            .clipboard()
            .write_text(ClipboardKind::Primary, "big ")
            .ok();
        let mut field = drawn("a cat");
        field.select_all();
        assert_eq!(
            field.paste_primary_at(Point::new(21.0, 5.0), window.clipboard()),
            TextFieldResponse::Changed
        );
        assert_eq!(
            field.text(),
            "a big cat",
            "at the click, not over the selection"
        );
        assert_eq!(field.selection(), None);
    }

    #[test]
    fn test_the_emacs_keys_stay_text_keys_and_the_rest_are_left_to_the_app() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = TextField::with_text("one two");
        assert_eq!(
            keys(&mut field, &mut window, &["C-w"]),
            TextFieldResponse::Changed
        );
        assert_eq!(field.text(), "one ");
        keys(&mut field, &mut window, &["C-a", "C-y", " "]);
        assert_eq!(field.text(), "two one ", "C-a is the line start, C-y yanks");
        keys(&mut field, &mut window, &["C-e", "M-b", "M-d"]);
        assert_eq!(field.text(), "two  ");
        for spec in ["<cr>", "<esc>", "<tab>", "<up>", "<down>", "M-x", "<f2>"] {
            let key = parse_key(spec).expect("a valid key");
            assert_eq!(
                field.handle_key(key, &mut window.cx()),
                TextFieldResponse::Ignored,
                "{spec}"
            );
        }
    }

    #[test]
    fn test_transpose_and_yank_pop_keys_edit_and_the_caret_reads_back() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = TextField::with_text("one two");
        keys(&mut field, &mut window, &["C-w", "C-a", "M-d", "C-y"]);
        assert_eq!(field.text(), "one ");
        assert_eq!(
            keys(&mut field, &mut window, &["M-y"]),
            TextFieldResponse::Changed
        );
        assert_eq!(field.text(), "two ", "M-y swaps in the older kill");
        keys(&mut field, &mut window, &["C-a", "C-f", "C-t"]);
        assert_eq!(field.text(), "wto ");
        assert_eq!(field.caret(), 2, "past the swapped pair");
    }

    #[test]
    fn test_emacs_word_keys_transpose_change_case_and_space() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = TextField::with_text("one two");
        keys(&mut field, &mut window, &["C-a", "M-t"]);
        assert_eq!(
            field.text(),
            "two one",
            "M-t swaps the words around the caret"
        );
        keys(&mut field, &mut window, &["C-a", "M-u"]);
        assert_eq!(field.text(), "TWO one");
        keys(&mut field, &mut window, &["M-c"]);
        assert_eq!(field.text(), "TWO One");
        keys(&mut field, &mut window, &["C-a", "M-l"]);
        assert_eq!(field.text(), "two One");
        let mut spaced = TextField::with_text("a    b");
        keys(
            &mut spaced,
            &mut window,
            &["C-a", "C-f", "C-f", "M-<space>"],
        );
        assert_eq!(spaced.text(), "a b", "a run of blanks becomes one space");
        let mut indented = TextField::with_text("   x");
        keys(&mut indented, &mut window, &["M-m"]);
        assert_eq!(indented.caret(), 3, "M-m goes to the first non-blank");
    }

    #[test]
    fn test_the_region_grows_with_motions_and_is_copied_killed_or_dropped() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = TextField::with_text("one two three");
        keys(&mut field, &mut window, &["C-a", "C-<space>", "M-f", "M-f"]);
        assert_eq!(field.line.selected_text(), Some("one two"));
        keys(&mut field, &mut window, &["C-x", "C-x"]);
        assert_eq!(field.caret(), 0, "C-x C-x swaps the caret and the mark");
        assert_eq!(field.line.selected_text(), Some("one two"));
        keys(&mut field, &mut window, &["M-w"]);
        assert_eq!(field.line.selected_text(), None, "M-w leaves the region");
        assert_eq!(window.cx().clipboard().take_copied(), ["one two"]);
        keys(&mut field, &mut window, &["C-e", "C-y"]);
        assert_eq!(
            field.text(),
            "one two threeone two",
            "M-w kept it for a yank"
        );
        keys(&mut field, &mut window, &["C-<space>", "C-b"]);
        assert_eq!(
            field.handle_key(parse_key("C-g").expect("a key"), &mut window.cx()),
            TextFieldResponse::Handled
        );
        assert_eq!(field.line.selected_text(), None, "C-g drops the region");
        assert_eq!(
            field.handle_key(parse_key("C-g").expect("a key"), &mut window.cx()),
            TextFieldResponse::Ignored,
            "with nothing to drop, C-g is the app's"
        );
    }

    #[test]
    fn test_a_count_runs_the_next_key_that_many_times_and_undo_has_emacs_keys() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = TextField::with_text("abcdef");
        keys(&mut field, &mut window, &["C-a", "M-3", "C-d"]);
        assert_eq!(field.text(), "def");
        keys(&mut field, &mut window, &["M-2", "x"]);
        assert_eq!(field.text(), "xxdef");
        keys(&mut field, &mut window, &["C-/"]);
        assert_eq!(field.text(), "def", "C-/ undoes the typing");
    }

    #[test]
    fn test_every_field_of_the_thread_shares_one_kill_ring() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut first = TextField::with_text("kept");
        keys(&mut first, &mut window, &["C-u"]);
        let mut second = TextField::with_text("");
        keys(&mut second, &mut window, &["C-y"]);
        assert_eq!(
            second.text(),
            "kept",
            "C-u killed to the start, readline's way"
        );
    }

    #[test]
    fn test_a_committed_composition_replaces_the_selection() {
        let mut field = TextField::with_text("ab");
        field.select_all();
        let compose = ImeInput::Preedit(Composition {
            cursor: Some((2, 2)),
            text: "ni".into(),
        });
        assert_eq!(field.handle_ime(&compose), TextFieldResponse::Handled);
        assert_eq!(field.text(), "ab", "composing types nothing yet");
        let commit = ImeInput::Commit("你".into());
        assert_eq!(field.handle_ime(&commit), TextFieldResponse::Changed);
        assert_eq!((field.text(), field.selection()), ("你", None));
    }

    #[test]
    fn test_presses_place_the_caret_and_quick_ones_select_a_word_then_everything() {
        let mut field = drawn("foo bar baz");
        let start = Instant::now();
        let at = |cells: f32| Point::new(cells * 10.0, 10.0);
        field.press_at(at(5.2), start, false, false);
        assert_eq!((field.line.caret(), field.selection()), (5, None));
        field.press_at(at(5.2), start + Duration::from_millis(100), false, false);
        assert_eq!(field.selection(), Some(4..7), "a double click selects bar");
        field.press_at(at(5.2), start + Duration::from_millis(200), false, false);
        assert_eq!(field.selection(), Some(0..11), "a triple click selects all");
        field.press_at(at(1.0), start + Duration::from_secs(2), false, false);
        field.press_at(at(9.0), start + Duration::from_secs(4), true, false);
        assert_eq!(
            field.selection(),
            Some(1..9),
            "Shift extends from the caret"
        );
    }

    #[test]
    fn test_a_drag_selects_from_the_press_and_stops_on_release() {
        let mut field = drawn("foo bar baz");
        field.press_at(Point::new(20.0, 10.0), Instant::now(), false, false);
        assert_eq!(
            field.drag_to(Point::new(60.0, 10.0)),
            TextFieldResponse::Handled
        );
        assert_eq!(field.selection(), Some(2..6));
        assert_eq!(
            field.drag_to(Point::new(-40.0, 10.0)),
            TextFieldResponse::Handled
        );
        assert_eq!(
            field.selection(),
            Some(0..2),
            "left of the field, the start"
        );
        field.dragging = false;
        assert_eq!(
            field.drag_to(Point::new(60.0, 10.0)),
            TextFieldResponse::Ignored
        );
    }

    #[test]
    fn test_the_scroll_moves_only_as_far_as_keeps_the_caret_in_sight() {
        assert_eq!(scroll_to_caret(0, 3, 20, 10), 0, "in sight: no move");
        assert_eq!(
            scroll_to_caret(0, 15, 20, 10),
            6,
            "the caret on the last column"
        );
        assert_eq!(
            scroll_to_caret(8, 4, 20, 10),
            4,
            "back to a caret on the left"
        );
        assert_eq!(
            scroll_to_caret(9, 12, 12, 10),
            3,
            "no blank beyond the caret's cell"
        );
        assert_eq!(scroll_to_caret(5, 0, 0, 10), 0, "a cleared line");
    }

    #[test]
    fn test_a_long_text_scrolls_to_the_caret_and_a_press_lands_on_what_is_drawn() {
        let mut frame = offscreen::plain_frame(400, 300);
        let width = frame.cell_metrics().width;
        let mut field = TextField::with_text(&"x".repeat(30)).with_monospace_font();
        field.draw(
            &mut frame,
            Rect::new(0.0, 0.0, 10.0 * width, 40.0),
            &Theme::dark(),
        );
        assert_eq!(
            field.scroll, 21,
            "the caret after the last x on the last column"
        );
        field.press_at(Point::new(width * 0.2, 10.0), Instant::now(), false, false);
        assert_eq!(field.line.caret(), 21, "the first cell drawn");
    }

    #[test]
    fn test_the_field_describes_its_text_placeholder_and_selection() {
        let id = FocusId::new("rename");
        let mut frame = offscreen::plain_frame(400, 300);
        let mut field = TextField::with_text("aé.txt")
            .with_label("Rename")
            .with_placeholder("New name");
        field.select(0..3);
        field.draw(&mut frame, Rect::new(0.0, 0.0, 200.0, 30.0), &Theme::dark());
        field.access(&mut frame, id);
        let update = frame.access.tree_update("t");
        let input = find_node(&update, id).expect("described");
        assert_eq!(
            (
                input.role(),
                input.label(),
                input.value(),
                input.placeholder()
            ),
            (
                Role::TextInput,
                Some("Rename"),
                Some("aé.txt"),
                Some("New name")
            )
        );
        let selection = input.text_selection().expect("a selection");
        assert_eq!(
            (
                selection.anchor.character_index,
                selection.focus.character_index
            ),
            (0, 2),
            "characters, not bytes"
        );
        let run = find_node(&update, id.child(0)).expect("a text run");
        assert_eq!(run.character_lengths(), [1, 2, 1, 1, 1, 1]);
    }

    #[test]
    fn test_a_borderless_field_draws_its_fill_and_no_border_even_focused() {
        let theme = Theme::dark();
        let mut field = TextField::with_text("hello").with_frame().without_border();
        field.set_focused(true);
        let area = Rect::new(0.0, 0.0, 300.0, 40.0);
        let Some(snapshot) = offscreen::render(300, 40, |frame| {
            frame.clear(Rgba::from(theme.surface));
            field.draw(frame, area, &theme);
        }) else {
            return;
        };
        snapshot.assert_pixel(
            150.0,
            20.0,
            theme.background,
            "the field's fill to its edge",
        );
        snapshot.assert_pixel(0.5, 20.0, theme.background, "no border at its edge");
    }

    #[test]
    fn test_a_focused_framed_field_draws_its_selection_caret_and_accent_border() {
        let theme = Theme::dark();
        let mut field = TextField::with_text("hello world")
            .with_frame()
            .with_monospace_font();
        field.set_focused(true);
        field.select(0..5);
        let area = Rect::new(0.0, 0.0, 300.0, 40.0);
        let Some(snapshot) = offscreen::render(300, 40, |frame| {
            frame.clear(Rgba::from(theme.surface));
            field.draw(frame, area, &theme);
        }) else {
            return;
        };
        let cell = snapshot.metrics().width;
        snapshot.assert_pixel(0.0, 20.0, theme.accent, "the focused border");
        snapshot.assert_pixel(150.0, 2.0, theme.background, "the field's fill");
        let selected = Rect::new(cell * 1.5, 12.0, cell * 4.0, 16.0);
        assert!(
            snapshot.contains_color(selected, theme.selection),
            "the selection"
        );
        let caret = Rect::new(cell * 6.0, 12.0, 4.0, 16.0);
        assert!(snapshot.contains_color(caret, theme.cursor), "the caret");
    }

    #[test]
    fn test_a_drag_over_the_field_selects_under_a_text_beam_and_fills_the_primary_selection() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = drawn("report.txt");
        let mut send = |input: Input, field: &mut TextField| {
            window.send(&input, |input, cx| field.handle(input, cx))
        };
        send(Input::PointerMoved(Point::new(1.0, 5.0)), &mut field);
        let press = ButtonInput::press(PointerButton::Left, Point::new(1.0, 5.0));
        assert_eq!(
            send(Input::PointerButton(press), &mut field),
            TextFieldResponse::Handled
        );
        send(Input::PointerMoved(Point::new(61.0, 5.0)), &mut field);
        assert_eq!(field.selection(), Some(0..6));
        let release = ButtonInput::release(PointerButton::Left, Point::new(61.0, 5.0));
        send(Input::PointerButton(release), &mut field);
        assert_eq!(
            field.cursor_at(Point::new(61.0, 5.0)),
            Some(CursorIcon::Text)
        );
        assert_eq!(
            field.cursor_at(Point::new(1.0, 500.0)),
            None,
            "the arrow past the field once the press is let go"
        );
        if HAS_PRIMARY_SELECTION {
            assert_eq!(
                window
                    .clipboard()
                    .read_text(ClipboardKind::Primary)
                    .as_deref(),
                Some("report"),
                "written once the button is let go"
            );
        }
    }

    /// A left press at `at`, moves to `to`, and the drags it asked for.
    fn drag_from(window: &mut TestWindow, field: &mut TextField, at: Point, to: Point) -> usize {
        let press = ButtonInput::press(PointerButton::Left, at);
        window.feed(field, &Input::PointerButton(press));
        window.feed(field, &Input::PointerMoved(to));
        let actions = window.take_actions();
        let drags = actions
            .iter()
            .filter(|action| matches!(action, WindowAction::DragOut(_)));
        drags.count()
    }

    #[test]
    fn test_the_selection_is_dragged_and_a_drop_moves_or_types_it() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let area = Rect::new(0.0, 0.0, 300.0, 20.0);
        let mut field = TextField::with_text("one two three").with_monospace_font();
        let draw = |field: &mut TextField, window: &TestWindow| {
            field.draw(&mut window.frame(), area, &Theme::dark());
        };
        draw(&mut field, &window);
        let cell = window.frame().cell_metrics().width;
        let at = |column: f32| Point::new(column * cell, 10.0);
        let drop = |text: &str, column: f32| {
            Input::TextDropped(TextInput {
                position: Some(at(column)),
                text: text.into(),
            })
        };
        assert_eq!(drag_from(&mut window, &mut field, at(0.0), at(4.0)), 0);
        let release = ButtonInput::release(PointerButton::Left, at(4.0));
        window.feed(&mut field, &Input::PointerButton(release));
        assert_eq!(field.line.selected_text(), Some("one "));
        draw(&mut field, &window);
        // As a press long after the last.
        field.clicks = None;
        assert_eq!(drag_from(&mut window, &mut field, at(1.2), at(9.0)), 1);
        assert_eq!(field.line.selected_text(), Some("one "), "still selected");
        window.drag_text_over();
        window.feed(&mut field, &Input::PointerMoved(at(8.0)));
        assert_eq!(field.text_drag.landing(), Some(8), "shown where it lands");
        window.feed(&mut field, &drop("one ", 8.0));
        assert_eq!(field.text(), "two one three", "its own text moves");
        assert_eq!(field.line.selected_text(), Some("one "));
        assert_eq!(field.text_drag.landing(), None);
        window.feed(&mut field, &drop("one ", 0.0));
        assert_eq!(field.text(), "one two one three", "another's is typed");
        let outside = Input::TextDropped(TextInput {
            position: Some(Point::new(10.0, 200.0)),
            text: "no".into(),
        });
        let answer = window.feed(&mut field, &outside);
        assert_eq!(answer, TextFieldResponse::Ignored);
    }

    #[test]
    fn test_a_click_on_the_selection_places_the_caret_and_a_masked_one_is_kept() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let area = Rect::new(0.0, 0.0, 300.0, 20.0);
        let mut field = TextField::with_text("secret").with_monospace_font();
        field.line.select_all();
        field.draw(&mut window.frame(), area, &Theme::dark());
        let cell = window.frame().cell_metrics().width;
        let at = Point::new(3.1 * cell, 10.0);
        let press = ButtonInput::press(PointerButton::Left, at);
        window.feed(&mut field, &Input::PointerButton(press));
        assert_eq!(field.line.selected_text(), Some("secret"));
        let release = ButtonInput::release(PointerButton::Left, at);
        window.feed(&mut field, &Input::PointerButton(release));
        assert_eq!((field.line.selection(), field.line.caret()), (None, 3));
        // As a press long after the last.
        field.clicks = None;
        field.set_masked(true);
        field.line.select_all();
        field.draw(&mut window.frame(), area, &Theme::dark());
        let far = Point::new(200.0, 10.0);
        assert_eq!(drag_from(&mut window, &mut field, at, far), 0, "a password");
    }

    #[test]
    fn test_one_handle_types_keys_and_committed_input_method_text() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = TextField::new();
        let key = |spec| Input::Key(parse_key(spec).expect("a valid key"));
        assert_eq!(
            window.feed(&mut field, &key("a")),
            TextFieldResponse::Changed
        );
        assert!(window.take_redraw());
        let compose = Input::Ime(ImeInput::Preedit(Composition {
            cursor: None,
            text: "ni".into(),
        }));
        assert_eq!(
            window.feed(&mut field, &compose),
            TextFieldResponse::Handled
        );
        let commit = Input::Ime(ImeInput::Commit("你".into()));
        assert_eq!(window.feed(&mut field, &commit), TextFieldResponse::Changed);
        assert_eq!(field.text(), "a你");
        assert_eq!(
            window.feed(&mut field, &key("<f2>")),
            TextFieldResponse::Ignored
        );
    }

    #[test]
    fn test_a_modern_framed_field_rounds_its_corners() {
        let theme = Theme {
            shape: Shape::MODERN,
            ..Theme::dark()
        };
        let mut field = TextField::new().with_frame();
        let area = Rect::new(0.0, 0.0, 300.0, 40.0);
        let Some(snapshot) = offscreen::render(300, 40, |frame| {
            frame.clear(Rgba::from(theme.surface));
            field.draw(frame, area, &theme);
        }) else {
            return;
        };
        snapshot.assert_pixel(0.0, 20.0, theme.border, "the left border");
        snapshot.assert_pixel(150.0, 20.0, theme.background, "the fill");
        snapshot.assert_pixel(0.0, 0.0, theme.surface, "the rounded-off corner");
    }

    /// `field` drawn `width` pixels wide at the top left of `window`'s
    /// frame, which it returns.
    fn draw_in(field: &mut TextField, window: &TestWindow, width: f32) -> Frame {
        let mut frame = window.frame();
        let height = frame.cell_metrics().height;
        field.draw(
            &mut frame,
            Rect::new(0.0, 0.0, width, height),
            &Theme::dark(),
        );
        frame
    }

    /// Where the glyphs of `field` landed when last drawn.
    fn glyphs(field: &TextField) -> &ParagraphLayout {
        let layout = field.layout.as_ref().expect("drawn");
        &layout.glyphs.as_ref().expect("laid out in glyphs").glyphs
    }

    /// A left press at `x` pixels along the first row.
    fn press(x: f32) -> Input {
        Input::PointerButton(ButtonInput::press(PointerButton::Left, Point::new(x, 5.0)))
    }

    #[test]
    fn test_a_proportional_press_lands_between_the_glyphs_under_it_not_on_cells() {
        let mut window = TestWindow::keyboard_first(400, 60);
        let mut field = TextField::with_text("iiiiWWWW");
        let frame = draw_in(&mut field, &window, 400.0);
        let cell = frame.cell_metrics().width;
        let x = glyphs(&field).caret_rect(6).x;
        assert!(
            (x - 6.0 * cell).abs() > cell / 2.0,
            "a font whose narrow and wide letters differ: {x} against {cell}"
        );
        window.feed(&mut field, &press(x + 1.0));
        assert_eq!((field.line.caret(), field.selection()), (6, None));
        let mut field = TextField::with_text("foo bar baz");
        draw_in(&mut field, &window, 400.0);
        let middle = glyphs(&field).caret_rect(5).x;
        window.feed(&mut field, &press(middle));
        window.feed(&mut field, &press(middle));
        assert_eq!(field.selection(), Some(4..7), "a double click selects bar");
    }

    #[test]
    fn test_typing_past_a_proportional_field_s_width_keeps_the_caret_in_sight() {
        let mut window = TestWindow::keyboard_first(400, 60);
        let mut field = TextField::new();
        let width = 80.0;
        let key = |spec| Input::Key(parse_key(spec).expect("a valid key"));
        for _ in 0..30 {
            window.feed(&mut field, &key("W"));
            draw_in(&mut field, &window, width);
            let caret = field.cursor_area().expect("drawn").x;
            assert!((0.0..width).contains(&caret), "{caret}");
        }
        assert!(field.scroll_x > width, "scrolled: {}", field.scroll_x);
        let caret = field.cursor_area().expect("drawn").x;
        let end = glyphs(&field).caret_rect(field.text().len()).x;
        assert!((caret - end).abs() < 0.5, "drawn where the caret is");
        window.feed(&mut field, &key("<home>"));
        draw_in(&mut field, &window, width);
        assert_eq!(field.scroll_x, 0.0, "back at the start");
        assert_eq!(field.cursor_area().map(|area| area.x), Some(0.0));
    }

    #[test]
    fn test_a_proportional_selection_fills_behind_its_glyphs_inside_the_field() {
        let window = TestWindow::keyboard_first(400, 60);
        let theme = Theme::dark();
        let mut field = TextField::with_text("hello world");
        field.select(2..5);
        let frame = draw_in(&mut field, &window, 400.0);
        let selection: Vec<Rect> = frame
            .draw
            .fills()
            .iter()
            .filter(|quad| quad.color == Rgba::from(theme.selection))
            .map(|quad| quad.rect)
            .collect();
        let (start, end) = (glyphs(&field).caret_rect(2), glyphs(&field).caret_rect(5));
        assert_eq!(selection.len(), 1, "{selection:?}");
        assert!((selection[0].x - start.x).abs() < 0.5);
        assert!((selection[0].x + selection[0].width - end.x).abs() < 0.5);
        assert_eq!(
            drawn_text(&frame),
            ["hello world"],
            "one shaped line of text"
        );
        assert!(
            frame.draw.text()[0].wrap.is_some(),
            "in the proportional font"
        );
    }

    #[test]
    fn test_a_proportional_composition_shows_inline_with_the_input_method_at_its_caret() {
        let mut window = TestWindow::keyboard_first(400, 60);
        let mut field = TextField::with_text("abcd");
        field.select(2..2);
        field.handle_ime(&ImeInput::Preedit(Composition {
            cursor: Some((1, 1)),
            text: "xyz".into(),
        }));
        let mut frame = draw_in(&mut field, &window, 400.0);
        assert_eq!(drawn_text(&frame), ["abxyzcd"], "inline at the caret");
        assert_eq!(
            frame.draw.decorations().len(),
            1,
            "the composition underlined"
        );
        let inside = glyphs(&field).caret_rect(3).x;
        assert_eq!(field.cursor_area().map(|area| area.x), Some(inside));
        let past = glyphs(&field).caret_rect(7).x + 10.0;
        window.feed(&mut field, &press(past));
        assert_eq!(
            field.line.caret(),
            4,
            "the end of the text, past the composition"
        );
        field.access(&mut frame, FocusId::new("query"));
        let update = frame.access.tree_update("t");
        let input = find_node(&update, FocusId::new("query")).expect("described");
        assert_eq!(input.value(), Some("abcd"), "without the composition");
        let run = find_node(&update, FocusId::new("query").child(0)).expect("a run");
        let positions = run.character_positions().expect("positions");
        assert_eq!(positions.len(), 4);
        assert!(
            positions[2] > positions[1] + 2.0 * run.character_widths().expect("widths")[1],
            "c after the composition: {positions:?}"
        );
    }

    #[test]
    fn test_proportional_right_to_left_text_and_a_placeholder_show_inside_the_field() {
        let window = TestWindow::keyboard_first(400, 60);
        let mut field = TextField::with_text("שלום עולם");
        draw_in(&mut field, &window, 200.0);
        let caret = field.cursor_area().expect("drawn").x;
        assert!((0.0..200.0).contains(&caret), "{caret}");
        let first = glyphs(&field).caret_rect(0).x;
        assert!(
            first > caret,
            "the first letter on the right: {first} {caret}"
        );
        let mut field = TextField::new().with_placeholder("Search the library");
        let frame = draw_in(&mut field, &window, 200.0);
        assert_eq!(drawn_text(&frame), ["Search the library"]);
        assert!(
            frame.draw.text()[0].wrap.is_some(),
            "in the proportional font"
        );
    }

    #[test]
    fn test_arrows_with_a_right_to_left_selection_go_to_its_side_they_point_to() {
        let mut window = TestWindow::keyboard_first(400, 60);
        for (spec, end) in [("<left>", 9), ("<right>", 1)] {
            let mut field = TextField::with_text("aשלום");
            field.select(1..9);
            field.handle_key(parse_key(spec).expect("a key"), &mut window.cx());
            assert_eq!(field.line.caret(), end, "{spec}");
        }
    }

    #[test]
    fn test_arrows_in_a_masked_field_follow_the_masks() {
        let mut window = TestWindow::keyboard_first(400, 60);
        let mut field = TextField::with_text("שלום").with_mask();
        field.handle_key(parse_key("<left>").expect("a key"), &mut window.cx());
        assert_eq!(field.line.caret(), 6);
    }

    #[test]
    fn test_a_placeholder_starts_clear_of_the_caret_at_the_field_s_start() {
        let window = TestWindow::keyboard_first(400, 60);
        for on_cells in [false, true] {
            let field = TextField::new().with_placeholder("Type to filter");
            let mut field = match on_cells {
                true => field.with_monospace_font(),
                false => field,
            };
            field.set_focused(true);
            let frame = draw_in(&mut field, &window, 200.0);
            let caret = field.cursor_area().expect("drawn");
            let hint = frame.draw.text()[0].origin.x;
            assert!(
                hint >= caret.x + CARET_WIDTH + 2.0,
                "the hint at {hint}, the caret at {}",
                caret.x
            );
        }
    }

    #[test]
    fn test_sync_keeps_the_caret_for_the_same_text_and_replaces_another() {
        let mut field = TextField::with_text("report.txt");
        field.select(0..6);
        let props = |text| TextFieldProps {
            label: None,
            placeholder: "Name",
            text,
        };
        field.sync(props("report.txt"));
        assert_eq!(field.selection(), Some(0..6), "the same text");
        assert_eq!(field.placeholder, "Name");
        field.sync(props("notes.md"));
        assert_eq!(field.text(), "notes.md");
        assert_eq!(field.selection(), None);
    }

    #[test]
    fn test_a_masked_field_shows_dots_copies_nothing_and_is_a_password_to_screen_readers() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut field = TextField::with_text("sé cret").with_mask();
        keys(&mut field, &mut window, &["S-<home>"]);
        for chord in [
            primary('c'),
            primary('x'),
            parse_key("C-<insert>").expect("a key"),
        ] {
            assert_eq!(
                field.handle_key(chord, &mut window.cx()),
                TextFieldResponse::Handled
            );
        }
        assert_eq!(field.text(), "sé cret", "a cut cuts nothing");
        let clipboard = window.clipboard();
        assert_eq!(clipboard.read_text(ClipboardKind::Clipboard), None);
        assert_eq!(
            clipboard.read_text(ClipboardKind::Primary),
            None,
            "nor selects"
        );
        let mut frame = offscreen::plain_frame(400, 40);
        field.draw(&mut frame, Rect::new(0.0, 0.0, 400.0, 40.0), &Theme::dark());
        let shown = drawn_text(&frame).concat();
        assert!(!shown.contains('s') && !shown.contains('é'), "{shown:?}");
        assert_eq!(shown.chars().filter(|c| *c == MASK).count(), 7, "{shown:?}");
        let id = FocusId::new("secret");
        field.access(&mut frame, id);
        let update = frame.access.tree_update("t");
        let node = find_node(&update, id).expect("described");
        assert_eq!(node.role(), Role::PasswordInput);
        assert_eq!(node.value(), Some("•••••••"));
    }

    #[test]
    fn test_a_masked_fields_offsets_map_to_the_same_characters_of_its_text() {
        let text = "aé€b";
        assert_eq!(masked_offset(text, 3), 2 * MASK.len_utf8(), "past a and é");
        assert_eq!(unmasked_offset(text, 2 * MASK.len_utf8()), 3);
        assert_eq!(
            unmasked_offset(text, 9 * MASK.len_utf8()),
            text.len(),
            "past the end"
        );
        let mut field = TextField::with_text(text).with_mask();
        field.line.move_to(1, false);
        field.line.move_to(6, true);
        let shown = field.masked_line().expect("masked");
        assert_eq!(
            shown.selection(),
            Some(MASK.len_utf8()..3 * MASK.len_utf8())
        );
    }

    #[test]
    fn test_a_search_field_s_clear_button_empties_it_and_goes_once_it_is_empty() {
        let mut window = TestWindow::keyboard_first(400, 60);
        let mut field = TextField::with_text("agent").with_search();
        draw_in(&mut field, &window, 400.0);
        let clear = field.layout.as_ref().and_then(|layout| layout.clear);
        let clear = clear.expect("a clear button while it holds text");
        let center = Point::new(clear.x + clear.width / 2.0, clear.y + clear.height / 2.0);
        let text_at = Point::new(clear.x - clear.width, center.y);
        let press_at = |point| Input::PointerButton(ButtonInput::press(PointerButton::Left, point));
        window.feed(&mut field, &press_at(text_at));
        let release = ButtonInput::release(PointerButton::Left, text_at);
        window.feed(&mut field, &Input::PointerButton(release));
        assert_eq!(field.text(), "agent", "a press on the text keeps it");
        window.feed(&mut field, &Input::PointerMoved(center));
        assert_eq!(field.cursor_at(center), Some(CursorIcon::Default));
        let response = window.feed(&mut field, &press_at(center));
        assert_eq!((response, field.text()), (TextFieldResponse::Changed, ""));
        draw_in(&mut field, &window, 400.0);
        let clear = field.layout.as_ref().and_then(|layout| layout.clear);
        assert_eq!(clear, None, "nothing to clear");
    }

    #[test]
    fn test_a_hint_shows_only_while_the_field_is_empty_and_unfocused() {
        let window = TestWindow::keyboard_first(400, 60);
        let shows_hint = |field: &mut TextField| {
            let frame = draw_in(field, &window, 400.0);
            drawn_text(&frame).iter().any(|text| text == "/")
        };
        let mut field = TextField::new().with_placeholder("Filter").with_hint("/");
        assert!(shows_hint(&mut field), "empty and unfocused");
        field.set_focused(true);
        assert!(!shows_hint(&mut field), "focused");
        field.set_focused(false);
        field.set_text("x");
        assert!(!shows_hint(&mut field), "holding text");
    }

    #[test]
    fn test_a_status_shows_only_while_the_field_holds_text_focused_or_not() {
        let window = TestWindow::keyboard_first(400, 60);
        let shows_status = |field: &mut TextField| {
            let frame = draw_in(field, &window, 400.0);
            drawn_text(&frame).iter().any(|text| text == "3 of 9")
        };
        let mut field = TextField::new().with_search().with_status("3 of 9");
        assert!(!shows_status(&mut field), "empty");
        field.set_text("x");
        assert!(shows_status(&mut field), "holding text");
        field.set_focused(true);
        assert!(shows_status(&mut field), "and focused");
    }
}
