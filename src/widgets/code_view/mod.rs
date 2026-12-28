//! [`CodeView`]: a monospace view of text as large as a whole source file
//! or log (100,000 lines and more), for a file preview, a diff, or, made
//! editable, a code editor: line numbers in a gutter, syntax colors, the
//! current line lit, a selection to copy, a search, and marks in the
//! gutter.
//!
//! The view keeps the text once and lays out only the rows in sight, so a
//! frame costs the same for a short file as for a huge one. Turning soft
//! wrap on (or resizing a wrapped view) measures every line once to count
//! its rows; scrolling never does, and an edit measures only the lines it
//! touched.
//!
//! Colors come from [`Highlight`] spans the app gives
//! [`CodeView::set_highlights`]: byte ranges of the text, each with a
//! highlight name resolved through the theme's
//! [`syntax`](crate::Theme::syntax) colors, so any highlighter works
//! (tree-sitter in the app, or [`Highlighter`](crate::widgets::Highlighter) behind
//! the `highlight` feature). Tabs are drawn to the next multiple of four
//! cells.
//!
//! Keys, while the app says the view is focused: Shift and an arrow
//! extend the selection from the cursor a character or a line, Shift+Home
//! and Shift+End to the ends of the line, the primary modifier (Ctrl, or
//! Cmd on macOS) with A selects everything and with C (like Ctrl+Insert)
//! copies the selection; Esc drops the selection. Every other key scrolls
//! as a [`ScrollView`] does, so an app with vim-style keys drives the
//! cursor itself through [`CodeView::set_cursor`] and
//! [`CodeView::set_selection`]. The pointer: a left press puts the cursor
//! there, a drag selects, a double press selects a word and a triple press
//! the line, Shift+press extends the selection, and the wheel and the
//! scrollbars scroll.
//!
//! A view is read-only until [`CodeView::set_editable`]. An editable one
//! takes the keys of a [`TextArea`](crate::widgets::TextArea), the Emacs
//! keys and undo among them, and those code needs:
//!
//! - Enter starts a new line with the indentation of the one it leaves;
//! - Tab indents to the next step, or every line of a selection over
//!   several; Shift+Tab takes a step off ([`CodeView::set_indent`]);
//! - Esc and then Tab leaves the view: the Tab is
//!   [`CodeViewResponse::Ignored`], for the app to move the focus with.
//!
//! It tells of each change with [`CodeViewResponse::Edited`]. Highlights,
//! marks, and matches move along with the text they are on until the app
//! sets new ones, so a highlighter may take its time.

mod edit;

use std::collections::BTreeMap;
use std::iter;
use std::mem;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use accesskit::{Action, Node, Role};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::ime::Preedit;
use super::super::app::mirror::Flip;
use super::super::app::widget::{Response, Widget};
use super::super::base::bidi;
use super::super::base::box_style::{Border, BoxStyle};
use super::super::base::clock;
use super::super::base::color::Rgba;
use super::super::base::cursor::CursorIcon;
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::motion::Blink;
use super::super::base::styled::{Span, StyledText, TextColor};
use super::super::base::text;
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::super::platform::clipboard::{ClipboardKind, SystemClipboard};
use super::super::render::font::CellMetrics;
use super::super::render::icon::{centered, line_side, logical};
use super::super::render::image::Svg;
use super::find::{Find, find_all};
use super::flow_list::ScrollAlign;
use super::scroll_view::ScrollView;
use super::text_drag::{HeldText, TextDrag};
use super::text_field::line::{Edit, LineEdit};
use super::text_field::{CARET_WIDTH, Clicks, TRIPLE_CLICK, publish_primary};
use super::text_runs::{TextLine, TextRuns};

// ========================================================================
// Constants
// ========================================================================

/// How many cells apart tab stops are.
pub(crate) const TAB_WIDTH: usize = 4;

/// The blank cells right of the line numbers, before the text.
const GUTTER_GAP_CELLS: usize = 1;

/// The cells a gutter mark takes, left of the line numbers.
const MARK_CELLS: usize = 2;

/// The alpha of the warning color behind a match that is not the current
/// one.
const MATCH_ALPHA: u8 = 0x60;

/// The color of text with no highlight.
const PLAIN: TextColor = TextColor::Token(ThemeToken::Foreground);

/// The thickness of the frame around the current match, in logical
/// pixels.
const CURRENT_MATCH_BORDER: f32 = 1.0;

/// What ends a line.
const LINE_FEED: char = '\n';

/// What one step of indentation is until the app says otherwise.
const DEFAULT_INDENT: &str = "    ";

/// What a line may end with before its line feed, left undrawn.
const CARRIAGE_RETURN: char = '\r';

// ========================================================================
// Data Structures
// ========================================================================

/// A monospace view of a large text, read-only until
/// [`CodeView::set_editable`]. The app owns it, gives it the text and its
/// highlights, hands it the window's pointer events (and its keys while it
/// has the focus), and draws it each frame.
#[derive(Clone, Debug)]
pub struct CodeView {
    /// The blink of an editable view's cursor.
    blink: Blink,
    /// The last press and how many quick presses on one spot led to it.
    clicks: Option<Clicks>,
    /// Whether a left press is held, selecting as it moves.
    dragging: bool,
    /// Where it was drawn last, or `None` before the first frame.
    drawn: Option<Drawn>,
    /// The text, its cursor, and its selection.
    edit: LineEdit,
    /// Whether the user may change the text.
    editable: bool,
    /// The search, if any.
    find: Option<Find<Range<usize>>>,
    /// What turns the window around for the view in one laid out from right
    /// to left: code reads from the left there too.
    flip: Flip,
    /// Whether the app gave the view the keyboard.
    focused: bool,
    /// Whether the next frame scrolls the cursor into sight, after an edit
    /// made the text another size.
    follow_cursor: bool,
    /// The cell Up and Down keep to, from the first of a run of them.
    goal: Option<usize>,
    /// Whether the gutter of line numbers and marks shows.
    gutter: bool,
    /// The syntax spans, sorted and apart.
    highlights: Vec<Highlight>,
    /// One step of indentation.
    indent: String,
    /// Whether Esc was the last key, so Tab leaves the view.
    leaving: bool,
    /// The cells each line takes unwrapped.
    line_cells: Vec<usize>,
    /// Where each line starts, a byte offset per line.
    line_starts: Vec<usize>,
    /// The gutter marks, by line.
    marks: BTreeMap<usize, GutterMark>,
    /// The cells of the widest line, for the width of an unwrapped view.
    max_cells: usize,
    /// A scroll asked for before the first frame, made on it.
    pending: Option<(usize, ScrollAlign)>,
    /// Text an input method is composing at the cursor.
    preedit: Option<Preedit>,
    /// The selection last written to the primary selection.
    primary_range: Option<Range<usize>>,
    /// The row each line starts on when wrapped, for the width it was
    /// counted at; `None` unwrapped, where each line is a row.
    rows: Option<RowIndex>,
    /// The scroll of the text.
    scroll: ScrollView,
    /// The drags of its selection and of text over it.
    text_drag: TextDrag,
    /// Whether long lines wrap (soft wrap) instead of scrolling sideways.
    wrap: bool,
}

/// A span of the text drawn in a highlight name's color.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Highlight {
    /// The highlight name (`keyword`, `string`, `function.method`), its
    /// color the theme's [`SyntaxColors::color`](crate::SyntaxColors::color).
    pub name: Arc<str>,
    /// The bytes of the text it covers.
    pub range: Range<usize>,
}

/// A mark in a line's gutter, left of its number: a diff sign, a
/// breakpoint, a warning.
#[derive(Clone, Debug, PartialEq)]
pub struct GutterMark {
    /// Its color, by theme role.
    pub color: ThemeToken,
    /// What it shows: a one-color icon, tinted in the color.
    pub icon: Svg,
}

/// What became of an input offered to a [`CodeView`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CodeViewResponse {
    /// The selection was copied to the clipboard.
    Copied,
    /// The user changed the text ([`CodeView::text`]).
    Edited,
    /// The view used the input: it scrolled, or a drag goes on.
    Handled,
    /// The input is not the view's.
    Ignored,
    /// The cursor moved or the selection changed.
    Moved,
}

/// The row each line starts on, for wrapping at `cols`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct RowIndex {
    /// The cells a row holds.
    cols: usize,
    /// The first row of each line, and the count of all rows last.
    starts: Vec<usize>,
}

/// Where the view was drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    /// The whole area.
    area: Rect,
    /// The size of a cell.
    metrics: CellMetrics,
    /// How far the text is scrolled.
    offset: Point,
    /// Physical pixels per logical pixel.
    scale_factor: f64,
    /// Where the text is, right of the gutter.
    text: Rect,
}

/// One row of the text: a whole line, or a part of a wrapped one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Row {
    /// Where it ends: its last byte's end, before any line feed.
    end: usize,
    /// The line it is part of.
    line: usize,
    /// Where it starts.
    start: usize,
    /// Whether it is its line's first row, which shows the line number.
    first: bool,
}

/// A row being styled, with the cells it takes so far, which tabs count
/// from.
#[derive(Default)]
struct TabbedLine {
    /// The cells so far.
    cells: usize,
    /// The text so far, its tabs as spaces.
    styled: StyledText,
}

// ========================================================================
// CodeView Implementations
// ========================================================================

impl CodeView {
    // --------------------------------------------------------------------
    // Text
    // --------------------------------------------------------------------

    /// A view of `text`, unwrapped, with line numbers, the cursor at its
    /// start.
    pub fn new(text: impl Into<String>) -> Self {
        let mut view = Self {
            blink: Blink::default(),
            clicks: None,
            dragging: false,
            drawn: None,
            edit: LineEdit::default(),
            editable: false,
            find: None,
            flip: Flip::default(),
            focused: false,
            follow_cursor: false,
            goal: None,
            gutter: true,
            highlights: Vec::new(),
            indent: DEFAULT_INDENT.to_owned(),
            leaving: false,
            line_cells: Vec::new(),
            line_starts: Vec::new(),
            marks: BTreeMap::new(),
            max_cells: 0,
            pending: None,
            preedit: None,
            primary_range: None,
            rows: None,
            scroll: ScrollView::default(),
            text_drag: TextDrag::default(),
            wrap: false,
        };
        view.set_text(text);
        view
    }

    /// Shows `text` instead, dropping the highlights, the marks, the
    /// search, the selection, and what undo held, the cursor at its start.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.edit = LineEdit::verbatim(text.into());
        let text = self.edit.text();
        self.line_starts = iter::once(0)
            .chain(text.match_indices(LINE_FEED).map(|(at, _)| at + 1))
            .collect();
        self.line_cells = (0..self.line_count())
            .map(|line| cells_of(self.line_text(line)))
            .collect();
        self.max_cells = self.widest_line();
        self.highlights.clear();
        self.marks.clear();
        self.find = None;
        self.goal = None;
        self.preedit = None;
        self.primary_range = None;
        self.rows = None;
    }

    /// The text shown.
    pub fn text(&self) -> &str {
        self.edit.text()
    }

    /// How many lines the text has: one more than its line feeds.
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Colors the text with `highlights`, replacing those before. They may
    /// come in any order; where two overlap, the later one starting wins
    /// from its start.
    pub fn set_highlights(&mut self, mut highlights: Vec<Highlight>) {
        highlights.sort_by_key(|highlight| highlight.range.start);
        let mut apart: Vec<Highlight> = Vec::with_capacity(highlights.len());
        for mut highlight in highlights {
            highlight.range.end = highlight.range.end.min(self.text().len());
            if highlight.range.is_empty() {
                continue;
            }
            if let Some(last) = apart.last_mut() {
                last.range.end = last.range.end.min(highlight.range.start);
                if last.range.is_empty() {
                    apart.pop();
                }
            }
            apart.push(highlight);
        }
        self.highlights = apart;
    }

    /// Shows `marks` in the gutter, one per line (counting from 0),
    /// replacing those before.
    pub fn set_marks(&mut self, marks: impl IntoIterator<Item = (usize, GutterMark)>) {
        self.marks = marks.into_iter().collect();
    }

    /// Shows the gutter of line numbers and marks (`true`, the default) or
    /// hides it.
    pub fn set_gutter(&mut self, gutter: bool) {
        self.gutter = gutter;
    }

    /// Wraps long lines at the view's width (`true`) or scrolls them
    /// sideways.
    pub fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
        if !wrap {
            self.rows = None;
        }
    }

    // --------------------------------------------------------------------
    // Cursor and selection
    // --------------------------------------------------------------------

    /// The cursor, a byte offset into the text.
    pub fn cursor(&self) -> usize {
        self.edit.caret()
    }

    /// Puts the cursor at byte `offset` (moved back to a character's
    /// start, held to the text), drops the selection, and scrolls the
    /// cursor into sight.
    pub fn set_cursor(&mut self, offset: usize) {
        self.edit.move_to(self.boundary(offset), false);
        self.goal = None;
        self.reveal_cursor();
    }

    /// The selected bytes, or `None` with nothing selected.
    pub fn selection(&self) -> Option<Range<usize>> {
        self.edit.selection()
    }

    /// Selects the bytes `range` (held to the text and to characters), the
    /// cursor at its end, scrolled into sight.
    pub fn set_selection(&mut self, range: Range<usize>) {
        self.edit.move_to(self.boundary(range.start), false);
        self.edit.move_to(self.boundary(range.end), true);
        self.goal = None;
        self.reveal_cursor();
    }

    /// The selected text, line feeds as they are, or `None` with nothing
    /// selected.
    pub fn selected_text(&self) -> Option<&str> {
        self.edit.selected_text()
    }

    /// The line (counting from 0) byte `offset` is on.
    pub fn line_of(&self, offset: usize) -> usize {
        self.line_starts.partition_point(|&start| start <= offset) - 1
    }

    /// Scrolls so that `line` (counting from 0) shows as `align` says, at
    /// once; made on the first frame when called before it.
    pub fn scroll_to_line(&mut self, line: usize, align: ScrollAlign) {
        let line = line.min(self.line_count() - 1);
        let Some(drawn) = self.drawn else {
            self.pending = Some((line, align));
            return;
        };
        let row_height = drawn.metrics.height;
        let top = self.first_row(line) as f32 * row_height;
        let height = self.rows_of(line) as f32 * row_height;
        let view = drawn.text.height;
        let y = match align {
            ScrollAlign::Bottom => top + height - view,
            ScrollAlign::Center => top + (height - view) / 2.0,
            ScrollAlign::Nearest if top < drawn.offset.y => top,
            ScrollAlign::Nearest if top + height > drawn.offset.y + view => top + height - view,
            ScrollAlign::Nearest => drawn.offset.y,
            ScrollAlign::Top => top,
        };
        self.scroll
            .scroll_to(Point::new(drawn.offset.x, y.max(0.0)));
    }

    // --------------------------------------------------------------------
    // Find
    // --------------------------------------------------------------------

    /// Highlights every match of `query` in the text, letters matching in
    /// either case unless `case_sensitive`; the current one is the first
    /// at or after the cursor, scrolled into sight. An empty query ends the
    /// search.
    pub fn set_find(&mut self, query: &str, case_sensitive: bool) {
        if query.is_empty() {
            self.find = None;
            return;
        }
        let matches = find_all(self.text(), query, case_sensitive);
        let cursor = self.cursor();
        self.find = Some(Find::new(query, case_sensitive, matches, |found| {
            found.start >= cursor
        }));
        self.reveal_match();
    }

    /// How many matches the search found; 0 without a search.
    pub fn match_count(&self) -> usize {
        self.find.as_ref().map_or(0, |find| find.matches().len())
    }

    /// The index of the current match, or `None` without one.
    pub fn current_match(&self) -> Option<usize> {
        self.find.as_ref()?.current()
    }

    /// Steps to the next match (after the last, the first), selects it,
    /// and scrolls it into sight.
    pub fn next_match(&mut self) {
        self.step_match(1);
    }

    /// Steps to the previous match (before the first, the last), selects
    /// it, and scrolls it into sight.
    pub fn previous_match(&mut self) {
        self.step_match(-1);
    }

    /// Moves the current match `delta` matches, wrapping.
    fn step_match(&mut self, delta: isize) {
        if self.find.as_mut().is_some_and(|find| find.step(delta)) {
            self.reveal_match();
        }
    }

    /// Selects the current match and scrolls it into sight.
    fn reveal_match(&mut self) {
        let found = self
            .find
            .as_ref()
            .and_then(|find| find.current_match().cloned());
        if let Some(found) = found {
            self.set_selection(found);
        }
    }

    // --------------------------------------------------------------------
    // Accessibility
    // --------------------------------------------------------------------

    /// Describes the view as last drawn to screen readers as `id`: a
    /// multiline text, read-only unless it is editable, holding the lines
    /// in sight (all of a huge file would cost every frame what scrolling
    /// saves), each row a text run (a child of `id`), with the selection,
    /// or the cursor of an editable view, when it lies in sight.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        self.flip
            .drawn(frame, |frame| self.describe_unturned(frame, id));
    }

    /// Describes the view as [`CodeView::access`] says, from the left in
    /// every window.
    fn describe_unturned(&self, frame: &mut Frame, id: FocusId) {
        let Some(drawn) = self.drawn else {
            return;
        };
        let runs = self.text_runs(id, drawn);
        let start = runs.lines().first().map_or(0, |line| line.range.start);
        let end = runs.lines().last().map_or(0, |line| line.range.end);
        let mut text = Node::new(Role::MultilineTextInput);
        match self.editable {
            true => text.add_action(Action::SetValue),
            false => text.set_read_only(),
        }
        text.set_value(&self.text()[start..end]);
        text.add_action(Action::SetTextSelection);
        let in_sight = |offset: usize| (start..=end).contains(&offset);
        let cursor = self.cursor();
        let caret = self.editable.then_some(cursor);
        if let Some(anchor) = self
            .edit
            .anchor()
            .or(caret)
            .filter(|&anchor| in_sight(anchor) && in_sight(cursor))
        {
            text.set_text_selection(runs.selection(anchor, cursor));
        }
        frame.enter_access(id, drawn.area, text);
        let metrics = drawn.metrics;
        runs.describe(
            frame,
            |line| {
                let y = drawn.text.y - drawn.offset.y + line.index as f32 * metrics.height;
                Rect::new(drawn.text.x, y, drawn.text.width, metrics.height)
            },
            |line, range| {
                let shown = &self.text()[line.range.clone()];
                let shown = shown.trim_end_matches(['\r', '\n']);
                let edge = |offset: usize| {
                    let cells = cells_to(shown, (offset - line.range.start).min(shown.len()));
                    drawn.text.x - drawn.offset.x + cells as f32 * metrics.width
                };
                Some((edge(range.start), edge(range.end)))
            },
        );
        frame.leave_access();
    }

    /// Does what a screen reader's `action` asks of the view, described as
    /// `id`: puts the cursor or the selection somewhere, or replaces the
    /// text of an editable view.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> CodeViewResponse {
        let Some(drawn) = self.drawn else {
            return CodeViewResponse::Ignored;
        };
        match action {
            AccessAction::SelectText(selection) => {
                let Some((anchor, focus)) = self.text_runs(id, drawn).offsets(selection) else {
                    return CodeViewResponse::Ignored;
                };
                self.edit.move_to(anchor, false);
                self.edit.move_to(focus, true);
                self.reveal_cursor();
                CodeViewResponse::Moved
            }
            AccessAction::SetText(value) if value.id == id && self.editable => {
                self.replace(0..self.text().len(), &value.text);
                CodeViewResponse::Edited
            }
            AccessAction::Click(_)
            | AccessAction::Decrement(_)
            | AccessAction::Focus(_)
            | AccessAction::Increment(_)
            | AccessAction::SetText(_) => CodeViewResponse::Ignored,
        }
    }

    /// The rows of the lines in sight in `drawn`, as the view described as
    /// `id` gives them to screen readers.
    fn text_runs(&self, id: FocusId, drawn: Drawn) -> TextRuns<'_> {
        let lines = self.lines_in_sight(drawn);
        let rows = self.first_row(lines.start)..self.first_row(lines.end);
        let starts: Vec<usize> = rows.clone().map(|row| self.row(row).start).collect();
        let end = self.line_end(lines.end.saturating_sub(1).max(lines.start));
        let described = rows
            .enumerate()
            .map(|(at, index)| TextLine {
                index,
                range: starts[at]..starts.get(at + 1).copied().unwrap_or(end),
            })
            .collect();
        TextRuns::new(id, self.text(), described)
    }

    // --------------------------------------------------------------------
    // Lines and rows
    // --------------------------------------------------------------------

    /// Where `line` ends: before its line feed and any carriage return.
    fn line_end(&self, line: usize) -> usize {
        let Some(next) = self.line_starts.get(line + 1) else {
            return self.text().len();
        };
        let end = next - 1;
        let start = self.line_starts[line];
        match self.text()[start..end].ends_with(CARRIAGE_RETURN) {
            true => end - 1,
            false => end,
        }
    }

    /// The text of `line`, without its line ending.
    fn line_text(&self, line: usize) -> &str {
        &self.text()[self.line_starts[line]..self.line_end(line)]
    }

    /// The cells of the widest line.
    fn widest_line(&self) -> usize {
        self.line_cells.iter().copied().max().unwrap_or(0)
    }

    /// The first row of `line`.
    fn first_row(&self, line: usize) -> usize {
        self.rows.as_ref().map_or(line, |rows| rows.starts[line])
    }

    /// How many rows `line` takes.
    fn rows_of(&self, line: usize) -> usize {
        self.first_row(line + 1) - self.first_row(line)
    }

    /// How many rows the text takes.
    fn row_count(&self) -> usize {
        self.first_row(self.line_count())
    }

    /// The `row`th row, held to the last.
    fn row(&self, row: usize) -> Row {
        let row = row.min(self.row_count().saturating_sub(1));
        let line = match &self.rows {
            Some(rows) => rows.starts.partition_point(|&start| start <= row) - 1,
            None => row,
        };
        let sub = row - self.first_row(line);
        let start = self.line_starts[line];
        let text = self.line_text(line);
        let breaks = match &self.rows {
            Some(rows) => row_breaks(text, rows.cols),
            None => vec![0],
        };
        let from = breaks.get(sub).copied().unwrap_or(text.len());
        let to = breaks.get(sub + 1).copied().unwrap_or(text.len());
        Row {
            end: start + to,
            first: sub == 0,
            line,
            start: start + from,
        }
    }

    /// The text of `row`.
    fn row_text(&self, row: Row) -> &str {
        &self.text()[row.start..row.end]
    }

    /// The last offset the cursor takes on `row`: its end, or on a row its
    /// line goes on after the boundary before its last character, since
    /// the end itself is the next row's start.
    fn last_offset(&self, row: Row) -> usize {
        match row.end < self.line_end(row.line) {
            true => self
                .row_text(row)
                .char_indices()
                .next_back()
                .map_or(row.start, |(at, _)| row.start + at),
            false => row.end,
        }
    }

    /// The row byte `offset` is on.
    fn row_of(&self, offset: usize) -> usize {
        let line = self.line_of(offset);
        let first = self.first_row(line);
        let Some(rows) = &self.rows else {
            return first;
        };
        let within = offset - self.line_starts[line];
        let breaks = row_breaks(self.line_text(line), rows.cols);
        first + breaks.partition_point(|&at| at <= within).saturating_sub(1)
    }

    /// Counts every line's rows for wrapping at `cols`, unless already
    /// counted for it.
    fn count_rows(&mut self, cols: usize) {
        let cols = cols.max(1);
        if self.rows.as_ref().is_some_and(|rows| rows.cols == cols) {
            return;
        }
        let mut starts = Vec::with_capacity(self.line_count() + 1);
        let mut row = 0;
        for line in 0..self.line_count() {
            starts.push(row);
            row += row_breaks(self.line_text(line), cols).len();
        }
        starts.push(row);
        self.rows = Some(RowIndex { cols, starts });
    }

    /// The lines with a row in sight in `drawn`.
    fn lines_in_sight(&self, drawn: Drawn) -> Range<usize> {
        let rows = self.rows_in_sight(drawn);
        let first = self.row(rows.start).line;
        let last = self.row(rows.end.saturating_sub(1).max(rows.start)).line;
        first..last + 1
    }

    /// The rows in sight in `drawn`.
    fn rows_in_sight(&self, drawn: Drawn) -> Range<usize> {
        let height = drawn.metrics.height;
        let first = (drawn.offset.y / height).floor().max(0.0) as usize;
        let end = ((drawn.offset.y + drawn.text.height) / height).ceil() as usize;
        first.min(self.row_count())..end.min(self.row_count())
    }

    /// `offset` moved back to the start of the character it is in, held
    /// to the text.
    fn boundary(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.text().len());
        while !self.text().is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    // --------------------------------------------------------------------
    // Input
    // --------------------------------------------------------------------

    /// Scrolls the cursor into sight, once drawn.
    fn reveal_cursor(&mut self) {
        let Some(drawn) = self.drawn else {
            self.pending = Some((self.line_of(self.cursor()), ScrollAlign::Center));
            return;
        };
        let index = self.row_of(self.cursor());
        let x = self.cursor_cells(self.row(index)) as f32 * drawn.metrics.width;
        let y = index as f32 * drawn.metrics.height;
        // The gutter covers the left of the view, so a cell shows only once
        // the gutter's width past it does too.
        let gutter = drawn.text.x - drawn.area.x;
        let (width, height) = (gutter + drawn.metrics.width, drawn.metrics.height);
        self.scroll.reveal(Rect::new(x, y, width, height));
    }

    /// The byte offset under `point` as last drawn: the nearest character
    /// boundary on the row there.
    fn offset_at(&self, point: Point) -> Option<usize> {
        let drawn = self.drawn?;
        let metrics = drawn.metrics;
        let y = point.y - drawn.text.y + drawn.offset.y;
        let row = self.row((y / metrics.height).floor().max(0.0) as usize);
        let x = point.x - drawn.text.x + drawn.offset.x;
        Some(self.offset_in(row, (x / metrics.width).max(0.0)))
    }

    /// The offset the cursor takes on `row` nearest `cells` from its left.
    fn offset_in(&self, row: Row, cells: f32) -> usize {
        let offset = row.start + offset_at_cells(self.row_text(row), cells);
        offset.min(self.last_offset(row))
    }

    /// The cells left of the cursor on `row`, which it is on, past what an
    /// input method composes there.
    fn cursor_cells(&self, row: Row) -> usize {
        let at = self.cursor() - row.start;
        let text = self.row_text(row);
        match &self.preedit {
            Some(preedit) => {
                let shown = [&text[..at], preedit.text(), &text[at..]].concat();
                cells_to(&shown, at + preedit.caret().unwrap_or(preedit.text().len()))
            }
            None => cells_to(text, at),
        }
    }

    /// Reacts to a key while focused, as the module documentation lists.
    fn handle_key(&mut self, key: Key, cx: &mut EventCx<'_>) -> CodeViewResponse {
        if !self.focused {
            return CodeViewResponse::Ignored;
        }
        if self.editable {
            return self.edit_by_key(key, cx);
        }
        let shift = key.mods == Mods::SHIFT;
        match key.code {
            KeyCode::Char('a') if key.mods == Mods::PRIMARY => {
                self.edit.select_all();
                return CodeViewResponse::Moved;
            }
            KeyCode::Char('c') if key.mods == Mods::PRIMARY => return self.copy(cx.clipboard()),
            KeyCode::Insert if key.mods == Mods::CTRL => return self.copy(cx.clipboard()),
            KeyCode::Esc if key.mods == Mods::NONE && self.selection().is_some() => {
                self.edit.move_to(self.cursor(), false);
                return CodeViewResponse::Moved;
            }
            KeyCode::Left if shift => _ = self.edit.move_left(true),
            KeyCode::Right if shift => _ = self.edit.move_right(true),
            KeyCode::Up if shift => _ = self.move_rows(-1, true),
            KeyCode::Down if shift => _ = self.move_rows(1, true),
            KeyCode::Home if shift => _ = self.move_to_row_edge(false, true),
            KeyCode::End if shift => _ = self.move_to_row_edge(true, true),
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
            | KeyCode::Up => {
                return match self.scroll.handle(&Input::Key(key), cx).is_ignored() {
                    true => CodeViewResponse::Ignored,
                    false => CodeViewResponse::Handled,
                };
            }
        }
        if !matches!(key.code, KeyCode::Down | KeyCode::Up) {
            self.goal = None;
        }
        self.reveal_cursor();
        CodeViewResponse::Moved
    }

    /// Moves the cursor `delta` rows down (up when negative) to the cell
    /// the first of a run of such moves left from, past the first or last
    /// row to the text's start or end.
    fn move_rows(&mut self, delta: isize, extend: bool) -> Edit {
        let index = self.row_of(self.cursor());
        let here = self.row(index);
        let goal = match self.goal {
            Some(goal) => goal,
            None => cells_to(self.row_text(here), self.cursor() - here.start),
        };
        self.goal = Some(goal);
        let offset = match index.checked_add_signed(delta) {
            None => 0,
            Some(target) if target >= self.row_count() => self.text().len(),
            Some(target) => self.offset_in(self.row(target), goal as f32),
        };
        self.edit.move_to(offset, extend)
    }

    /// Moves the cursor to the start of its row, or its end when `end`.
    fn move_to_row_edge(&mut self, end: bool, extend: bool) -> Edit {
        let row = self.row(self.row_of(self.cursor()));
        let offset = match end {
            true => self.last_offset(row),
            false => row.start,
        };
        self.edit.move_to(offset, extend)
    }

    /// Copies the selection to `clipboard`; ignored with nothing selected.
    fn copy(&self, clipboard: &mut SystemClipboard) -> CodeViewResponse {
        let Some(text) = self.selected_text() else {
            return CodeViewResponse::Ignored;
        };
        // Kept in the process when the system refuses it.
        let _ = clipboard.write_text(ClipboardKind::Clipboard, text);
        CodeViewResponse::Copied
    }

    /// Reacts to the pointer: a press over the text places the cursor (or
    /// extends the selection with Shift), a drag selects, and the rest
    /// goes to the scroll.
    fn handle_pointer(&mut self, input: &Input, cx: &mut EventCx<'_>) -> CodeViewResponse {
        match self.text_drag.follow(input) {
            Some(HeldText::Clicked(point)) => {
                if let Some(offset) = self.offset_at(point) {
                    self.edit.move_to(offset, false);
                }
                return CodeViewResponse::Moved;
            }
            Some(HeldText::Dragged) => {
                let text = self.selected_text().map(str::to_owned);
                self.text_drag.start(text.as_deref(), cx);
                return CodeViewResponse::Handled;
            }
            Some(HeldText::Held) => return CodeViewResponse::Handled,
            None => {}
        }
        let over_text = |point: Point| self.drawn.is_some_and(|drawn| drawn.text.contains(point));
        match input {
            Input::PointerButton(button)
                if button.button == PointerButton::Left
                    && button.pressed
                    && over_text(button.position) =>
            {
                let Some(offset) = self.offset_at(button.position) else {
                    return CodeViewResponse::Ignored;
                };
                let scale_factor = self.drawn.map_or(1.0, |drawn| drawn.scale_factor);
                let clicks =
                    Clicks::after(self.clicks, clock::now(), button.position, scale_factor);
                self.clicks = Some(clicks);
                self.goal = None;
                let on_selection = button.mods != Mods::SHIFT
                    && clicks.count == 1
                    && self
                        .selection()
                        .is_some_and(|range| range.contains(&offset));
                if self.text_drag.press(
                    button.position,
                    on_selection,
                    scale_factor,
                    cx.can_drag_text(),
                ) {
                    return CodeViewResponse::Handled;
                }
                match clicks.count {
                    1 => _ = self.edit.move_to(offset, button.mods == Mods::SHIFT),
                    TRIPLE_CLICK => {
                        let line = self.line_of(offset);
                        self.edit.move_to(self.line_starts[line], false);
                        self.edit.move_to(self.line_end(line), true);
                        return CodeViewResponse::Moved;
                    }
                    _ => {
                        self.edit.select_word_at(offset);
                        return CodeViewResponse::Moved;
                    }
                }
                self.dragging = true;
                CodeViewResponse::Moved
            }
            Input::PointerButton(button)
                if button.button == PointerButton::Left && !button.pressed && self.dragging =>
            {
                self.dragging = false;
                CodeViewResponse::Handled
            }
            Input::PointerMoved(point) if self.dragging => {
                let Some(offset) = self.offset_at(*point) else {
                    return CodeViewResponse::Handled;
                };
                if offset == self.cursor() {
                    return CodeViewResponse::Handled;
                }
                self.edit.move_to(offset, true);
                self.reveal_cursor();
                CodeViewResponse::Moved
            }
            input => match self.scroll.handle(input, cx).is_ignored() {
                true => CodeViewResponse::Ignored,
                false => CodeViewResponse::Handled,
            },
        }
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// How wide the gutter is in cells: a mark, the widest line number,
    /// and a gap; none without a gutter.
    fn gutter_cells(&self) -> usize {
        match self.gutter {
            true => MARK_CELLS + self.line_count().to_string().len() + GUTTER_GAP_CELLS,
            false => 0,
        }
    }

    /// Draws the view over `area`, from the left in every window.
    fn draw_unturned(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        self.text_drag.note_drawn(self.selection().is_some(), theme);
        let metrics = frame.cell_metrics();
        let gutter = self.gutter_cells() as f32 * metrics.width;
        let text_width = (area.width - gutter).max(0.0);
        if self.wrap {
            self.count_rows(metrics.cols_in(text_width));
        }
        let content_width = match self.wrap {
            true => text_width,
            false => (self.max_cells + 1) as f32 * metrics.width + gutter,
        };
        let content_height = self.row_count() as f32 * metrics.height;
        self.scroll.set_content_size(content_width, content_height);
        let follows = mem::take(&mut self.follow_cursor);
        let shown_before = self.drawn.map(|drawn| drawn.area);
        if follows {
            self.reveal_cursor();
        }
        let viewport = self.scroll.draw_at(frame, area, theme, clock::now());
        let text = Rect::new(
            viewport.x + gutter,
            viewport.y,
            (viewport.width - gutter).max(0.0),
            viewport.height,
        );
        self.drawn = Some(Drawn {
            area: viewport,
            metrics,
            offset: self.scroll.offset(),
            scale_factor: frame.scale_factor(),
            text,
        });
        // An edit that brings up a scrollbar leaves less room than there was.
        if follows && shown_before != Some(viewport) {
            self.reveal_cursor();
        }
        if let Some((line, align)) = self.pending.take() {
            self.scroll_to_line(line, align);
            self.drawn = self.drawn.map(|drawn| Drawn {
                offset: self.scroll.offset(),
                ..drawn
            });
        }
        let Some(drawn) = self.drawn else {
            return;
        };
        self.blink.set_interval(theme.motion.caret_blink);
        let landing = self.text_drag.landing().and_then(|at| self.place_of(at));
        frame.clipped(viewport, |frame| {
            for index in self.rows_in_sight(drawn) {
                let y = viewport.y + index as f32 * metrics.height - drawn.offset.y;
                self.draw_row(frame, index, y, drawn, theme);
            }
            if let Some(at) = landing {
                let width = logical(CARET_WIDTH, drawn.scale_factor);
                let place = Rect::new(at.x, at.y, width, metrics.height);
                frame.fill_rect_over_text(place, theme.accent);
            }
        });
    }

    /// Draws `row`, `index`th of the text, at `y`: its fills (the current
    /// line, the selection, the matches), its gutter, and its text.
    fn draw_row(&self, frame: &mut Frame, index: usize, y: f32, drawn: Drawn, theme: &Theme) {
        let row = self.row(index);
        let metrics = drawn.metrics;
        let left = drawn.text.x - drawn.offset.x;
        let text = self.row_text(row);
        let has_cursor = self.row_of(self.cursor()) == index;
        let full = Rect::new(drawn.text.x, y, drawn.text.width, metrics.height);
        if self.line_of(self.cursor()) == row.line {
            frame.fill_rect(full, theme.cursor_line);
        }
        // A selection or match running past the row's end takes one more
        // cell, for its line feed.
        let span_rects = |range: &Range<usize>| -> Vec<Rect> {
            let start = range.start.max(row.start);
            let end = range.end.min(row.end);
            let past = range.end > row.end && range.start <= row.end;
            let mut spans = match start < end {
                true => cell_spans(text, start - row.start..end - row.start),
                false => Vec::new(),
            };
            if past {
                let end = cells_of(text);
                match spans.last_mut() {
                    Some(last) if last.end == end => last.end += 1,
                    Some(_) | None => spans.push(end..end + 1),
                }
            }
            let rect = |cells: Range<usize>| {
                let x = left + cells.start as f32 * metrics.width;
                Rect::new(x, y, cells.len() as f32 * metrics.width, metrics.height)
            };
            spans.into_iter().map(rect).collect()
        };
        // Text being composed takes the place of the selection and moves
        // what follows it.
        let is_composing = self.preedit.is_some();
        if let Some(selection) = self.selection().filter(|_| !is_composing) {
            for rect in span_rects(&selection) {
                frame.fill_rect(rect, theme.selection);
            }
        }
        if let Some(find) = self.find.as_ref().filter(|_| !(is_composing && has_cursor)) {
            let first = find
                .matches()
                .partition_point(|found| found.end <= row.start);
            for (index, found) in find.matches()[first..].iter().enumerate() {
                if found.start > row.end {
                    break;
                }
                let is_current = find.current() == Some(first + index);
                let scale_factor = drawn.scale_factor;
                let style = match is_current {
                    true => BoxStyle {
                        border: Some(Border {
                            color: Rgba::from(theme.warning),
                            width: logical(CURRENT_MATCH_BORDER, scale_factor),
                        }),
                        ..theme.shape.highlight(theme.selection, scale_factor)
                    },
                    false => BoxStyle {
                        fill: theme.warning.with_alpha(MATCH_ALPHA),
                        ..theme.shape.highlight(theme.warning, scale_factor)
                    },
                };
                for rect in span_rects(found) {
                    frame.draw_box(rect, &style);
                }
            }
        }
        frame.draw_text(
            &self.styled(row, theme),
            Point::new(left, y),
            drawn.text,
            theme,
        );
        if row.first && self.gutter {
            self.draw_gutter(frame, row.line, y, drawn, theme);
        }
        let is_hidden = self
            .preedit
            .as_ref()
            .is_some_and(|preedit| preedit.caret().is_none());
        let is_lit = !self.editable || self.blink.is_visible(clock::now());
        if self.focused && has_cursor && is_lit && !is_hidden {
            let x = left + self.cursor_cells(row) as f32 * metrics.width;
            let width = logical(CARET_WIDTH, drawn.scale_factor);
            frame.fill_rect_over_text(Rect::new(x, y, width, metrics.height), theme.cursor);
        }
    }

    /// Draws the gutter of `line` at `y`: its mark and its number, right
    /// aligned, the cursor's line in the foreground and the rest muted.
    fn draw_gutter(&self, frame: &mut Frame, line: usize, y: f32, drawn: Drawn, theme: &Theme) {
        let metrics = drawn.metrics;
        let cells = self.gutter_cells();
        let gutter = Rect::new(
            drawn.area.x,
            y,
            cells as f32 * metrics.width,
            metrics.height,
        );
        let number = (line + 1).to_string();
        let digits = cells - MARK_CELLS - GUTTER_GAP_CELLS;
        let color = match self.line_of(self.cursor()) == line {
            true => ThemeToken::Foreground,
            false => ThemeToken::Muted,
        };
        let mut shown = StyledText::new();
        if let Some(mark) = self.marks.get(&line) {
            let room = Rect::new(
                gutter.x,
                y,
                MARK_CELLS as f32 * metrics.width,
                metrics.height,
            );
            let square = centered(room, line_side(metrics.height));
            frame.draw_icon(&mark.icon, square, theme.color(mark.color));
        }
        let pad = " ".repeat(MARK_CELLS + digits.saturating_sub(number.len()));
        shown.push(Span::new(format!("{pad}{number}"), TextColor::Token(color)));
        frame.draw_text(&shown, Point::new(gutter.x, y), gutter, theme);
    }

    /// The text of `row` in its highlight colors from `theme`, its tabs
    /// drawn as spaces to the next stop, with what an input method composes
    /// at the cursor.
    fn styled(&self, row: Row, theme: &Theme) -> StyledText {
        let mut line = TabbedLine::default();
        let cursor = self.cursor();
        let composed = self.preedit.as_ref().filter(|_| {
            (row.start..=row.end).contains(&cursor) && self.row(self.row_of(cursor)) == row
        });
        match composed {
            Some(preedit) => {
                self.push_highlighted(&mut line, row.start..cursor, theme);
                line.push(preedit.text(), PLAIN, true);
                self.push_highlighted(&mut line, cursor..row.end, theme);
            }
            None => self.push_highlighted(&mut line, row.start..row.end, theme),
        }
        line.styled
    }

    /// Adds the bytes `range` of the text to `line` in their highlight
    /// colors from `theme`.
    fn push_highlighted(&self, line: &mut TabbedLine, range: Range<usize>, theme: &Theme) {
        let text = self.text();
        let first = self
            .highlights
            .partition_point(|highlight| highlight.range.end <= range.start);
        let mut at = range.start;
        for highlight in &self.highlights[first..] {
            if highlight.range.start >= range.end {
                break;
            }
            let start = highlight.range.start.max(range.start);
            let end = highlight.range.end.min(range.end);
            if start > at {
                line.push(&text[at..start], PLAIN, false);
            }
            let color = theme
                .syntax
                .color(&highlight.name)
                .map_or(PLAIN, |color| TextColor::Rgba(Rgba::from(color)));
            line.push(&text[start..end], color, false);
            at = end;
        }
        if at < range.end {
            line.push(&text[at..range.end], PLAIN, false);
        }
    }
}

impl Default for CodeView {
    fn default() -> Self {
        Self::new("")
    }
}

impl Widget for CodeView {
    type Output = ();
    type Response = CodeViewResponse;

    /// A text beam over the text of an editable view, and wherever a press
    /// made in it is held, selecting.
    fn cursor_at(&self, point: Point) -> Option<CursorIcon> {
        let point = self.flip.point(point);
        let text = self.drawn.filter(|_| self.editable)?.text;
        (self.dragging || text.contains(point)).then_some(CursorIcon::Text)
    }

    /// Reacts to `input`: keys as the module documentation lists while
    /// focused, the pointer placing the cursor and selecting, and the rest
    /// scrolling; an editable view also takes input method text and text
    /// dropped on it. Asks for a redraw whenever it used the input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> CodeViewResponse {
        let input = &*self.flip.input(input);
        if matches!(
            input,
            Input::Ime(_) | Input::Key(_) | Input::PointerButton(_)
        ) {
            self.blink.reset(clock::now());
        }
        let response = match input {
            Input::Ime(ime) if self.editable => self.compose(ime),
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
            | Input::Ime(_)
            | Input::PointerButton(_)
            | Input::PointerLeft
            | Input::PointerMoved(_)
            | Input::Wheel(_) => match self.take_text(input, cx) {
                Some(response) => response,
                None => self.handle_pointer(input, cx),
            },
        };
        if self.editable && !self.dragging {
            publish_primary(&self.edit, &mut self.primary_range, cx.clipboard());
        }
        if !response.is_ignored() {
            cx.request_redraw();
        }
        response
    }

    /// Draws the view over `area` in `theme`'s colors: the gutter at the
    /// left, the rows in sight, and the scrollbars.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        self.flip = Flip::unturned(frame, area);
        self.flip
            .drawn(frame, |frame| self.draw_unturned(frame, area, theme));
    }

    /// Tells the view whether it has the keyboard; it takes keys and draws
    /// its cursor only while it does.
    fn set_focused(&mut self, focused: bool) {
        if focused && !self.focused {
            self.blink.reset(clock::now());
        }
        if self.focused && !focused {
            self.leaving = false;
            self.preedit = None;
        }
        self.focused = focused;
        self.scroll.set_focused(focused);
    }

    /// Whether the app last said the view has the keyboard.
    fn is_focused(&self) -> bool {
        self.focused
    }

    /// Asks for the next frame of a scroll glide under way, and for the one
    /// that shows or hides an editable view's cursor; call it from
    /// [`Application::about_to_wait`](crate::Application::about_to_wait).
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let scroll = self.scroll.about_to_wait(cx);
        if !self.editable || !self.focused {
            return scroll;
        }
        self.blink.drive();
        let blink = self.blink.next_frame(clock::now());
        if let Some(next) = blink {
            cx.request_redraw_at(next);
        }
        scroll.into_iter().chain(blink).min()
    }
}

impl Response for CodeViewResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// TabbedLine Implementations
// ========================================================================

impl TabbedLine {
    /// Adds `text` in `color`, underlined when `is_composed`, its tabs as
    /// spaces to the next stop.
    fn push(&mut self, text: &str, color: TextColor, is_composed: bool) {
        let shown = expand_tabs(text, &mut self.cells);
        let span = Span::new(shown, color);
        self.styled.push(match is_composed {
            true => span.underlined(),
            false => span,
        });
    }
}

// ========================================================================
// Highlight Implementations
// ========================================================================

impl Highlight {
    /// The bytes `range` drawn in the color of highlight `name`.
    pub fn new(range: Range<usize>, name: impl Into<Arc<str>>) -> Self {
        Self {
            name: name.into(),
            range,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The cells `c` takes drawn at cell `at` of its row: a tab to the next
/// stop, a control character none, others their width.
pub(crate) fn advance(at: usize, c: char) -> usize {
    match c {
        '\t' => TAB_WIDTH - at % TAB_WIDTH,
        c => text::char_width(c),
    }
}

/// The cells `text` takes drawn from the start of a row.
fn cells_of(text: &str) -> usize {
    text.chars().fold(0, |cells, c| cells + advance(cells, c))
}

/// `text` with its tabs as spaces to the next stop, drawn from cell
/// `cells` of its row, which moves past it.
fn expand_tabs(text: &str, cells: &mut usize) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        let width = advance(*cells, c);
        match c {
            '\t' => shown.extend(iter::repeat_n(' ', width)),
            c => shown.push(c),
        }
        *cells += width;
    }
    shown
}

/// Where byte `offset` of `row` is once its tabs are spaces.
fn expanded_offset(row: &str, offset: usize) -> usize {
    expand_tabs(&row[..offset], &mut 0).len()
}

/// The cells left of the cursor before byte `offset` of `row`.
fn cells_to(row: &str, offset: usize) -> usize {
    match bidi::has_rtl(row) {
        true => bidi::cells_to(&expand_tabs(row, &mut 0), expanded_offset(row, offset)),
        false => cells_of(&row[..offset]),
    }
}

/// The character boundary of `row` nearest `wanted` cells from its left.
fn offset_at_cells(row: &str, wanted: f32) -> usize {
    if bidi::has_rtl(row) {
        let shown = bidi::offset_at_cells(&expand_tabs(row, &mut 0), wanted);
        return row
            .char_indices()
            .map(|(at, _)| at)
            .find(|&at| expanded_offset(row, at) >= shown)
            .unwrap_or(row.len());
    }
    let mut cells = 0;
    for (at, c) in row.char_indices() {
        let width = advance(cells, c);
        if wanted < cells as f32 + width as f32 / 2.0 {
            return at;
        }
        cells += width;
    }
    row.len()
}

/// The cells the bytes `range` of `row` cover, piece by piece from the
/// left.
fn cell_spans(row: &str, range: Range<usize>) -> Vec<Range<usize>> {
    match bidi::has_rtl(row) {
        true => {
            let range = expanded_offset(row, range.start)..expanded_offset(row, range.end);
            bidi::spans(&expand_tabs(row, &mut 0), &range)
        }
        false => iter::once(cells_of(&row[..range.start])..cells_of(&row[..range.end])).collect(),
    }
}

/// Where each row of `line` starts when it wraps at `cols` cells: byte
/// offsets, the first 0. A character too wide for what is left of a row
/// starts the next.
fn row_breaks(line: &str, cols: usize) -> Vec<usize> {
    let mut breaks = vec![0];
    let mut cells = 0;
    for (at, c) in line.char_indices() {
        let width = advance(cells, c);
        if cells + width > cols && cells > 0 {
            breaks.push(at);
            cells = 0;
        }
        cells += advance(cells, c);
    }
    breaks
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::context::DragContents;
    use crate::app::context::WindowAction;
    use crate::app::offscreen;
    use crate::base::color::Rgb;
    use crate::base::key::parse_key;
    use crate::input::event::ButtonInput;
    use crate::render::icon::Icon;
    use crate::testing::{TestWindow, drawn_icons, drawn_text, ui_text};

    const SOURCE: &str = "fn main() {\n\tlet x = 1;\n}\n";

    fn key(spec: &str) -> Input {
        Input::Key(parse_key(spec).expect("a valid key"))
    }

    /// The platform's command modifier with `c`: copy, or select all.
    fn primary(c: char) -> Input {
        Input::Key(Key::new(KeyCode::Char(c), Mods::PRIMARY))
    }

    /// `view` drawn over all of `window`, returning the frame.
    fn draw(window: &TestWindow, view: &mut CodeView) -> Frame {
        let mut frame = window.frame();
        let bounds = frame.bounds();
        view.draw(&mut frame, bounds, &Theme::dark());
        frame
    }

    /// The point at the middle of cell `col` of row `row` of the text.
    fn cell(view: &CodeView, row: usize, col: usize) -> Point {
        let drawn = view.drawn.expect("drawn");
        let metrics = drawn.metrics;
        Point::new(
            drawn.text.x + (col as f32 + 0.25) * metrics.width,
            drawn.text.y + (row as f32 + 0.5) * metrics.height,
        )
    }

    #[test]
    fn test_a_huge_text_lays_out_only_the_rows_in_sight() {
        let text: String = (0..100_000).map(|line| format!("line {line}\n")).collect();
        let window = TestWindow::new(400, 200);
        let mut view = CodeView::new(text);
        let frame = draw(&window, &mut view);
        let rows = view.rows_in_sight(view.drawn.expect("drawn")).len();
        assert!(rows <= 200, "{rows} rows laid out");
        let drawn = drawn_text(&frame);
        assert!(
            drawn.len() <= 2 * rows + 2,
            "{} pieces of text",
            drawn.len()
        );
        view.scroll_to_line(99_000, ScrollAlign::Top);
        let frame = draw(&window, &mut view);
        assert!(
            drawn_text(&frame).iter().any(|text| text == "line 99000"),
            "scrolled to the line asked for"
        );
    }

    #[test]
    fn test_highlights_take_their_theme_colors_and_overlaps_cut_the_earlier() {
        let red = Rgb::new(255, 0, 0);
        let theme = Theme {
            syntax: crate::base::syntax::SyntaxColors::new().with("keyword", red),
            ..Theme::dark()
        };
        let mut view = CodeView::new("fn main");
        view.set_highlights(vec![
            Highlight::new(3..7, "function"),
            Highlight::new(0..5, "keyword"),
        ]);
        assert_eq!(view.highlights[0].range, 0..3, "cut at the next start");
        let styled = view.styled(view.row(0), &theme);
        let spans = styled.spans();
        assert_eq!(spans[0].text, "fn ");
        assert_eq!(spans[0].color, TextColor::Rgba(Rgba::from(red)));
        assert_eq!(spans[1].text, "main");
        assert_eq!(
            spans[1].color,
            TextColor::Token(ThemeToken::Foreground),
            "a name the theme does not color is plain"
        );
    }

    #[test]
    fn test_tabs_reach_the_next_stop_and_rows_break_before_a_wide_character() {
        assert_eq!(cells_of("\tx"), TAB_WIDTH + 1);
        assert_eq!(cells_of("ab\tx"), TAB_WIDTH + 1);
        assert_eq!(row_breaks("abcdef", 4), [0, 4]);
        assert_eq!(row_breaks("abc漢x", 4), [0, 3], "the wide one starts a row");
        assert_eq!(row_breaks("", 4), [0], "an empty line is one row");
    }

    #[test]
    fn test_wrapping_counts_rows_and_maps_offsets_onto_them() {
        let window = TestWindow::new(400, 200);
        let long = "x".repeat(100);
        let mut view = CodeView::new(format!("short\n{long}\nend"));
        view.set_gutter(false);
        view.set_wrap(true);
        draw(&window, &mut view);
        let cols = view.rows.as_ref().expect("counted").cols;
        let wrapped = 100usize.div_ceil(cols);
        assert_eq!(view.row_count(), 2 + wrapped);
        assert_eq!(
            view.row(1 + wrapped).line,
            2,
            "the last line after the wrapped ones"
        );
        let offset = 6 + cols + 1;
        assert_eq!(view.row_of(offset), 2, "on the long line's second row");
        view.set_wrap(false);
        assert_eq!(view.row_count(), 3);
    }

    #[test]
    fn test_find_selects_each_match_in_turn_and_wraps() {
        let mut view = CodeView::new("one two one\nthree ONE");
        view.set_find("one", false);
        assert_eq!(view.match_count(), 3);
        assert_eq!(view.selected_text(), Some("one"));
        assert_eq!(view.selection(), Some(0..3));
        view.next_match();
        view.next_match();
        assert_eq!(view.selection(), Some(18..21), "either case");
        view.next_match();
        assert_eq!(view.current_match(), Some(0), "after the last, the first");
        view.set_find("one", true);
        assert_eq!(view.match_count(), 2);
    }

    #[test]
    fn test_shift_arrows_select_and_copy_takes_the_lines_as_they_are() {
        let mut window = TestWindow::new(400, 200);
        let mut view = CodeView::new(SOURCE);
        view.set_focused(true);
        draw(&window, &mut view);
        assert_eq!(
            window.feed(&mut view, &key("S-<down>")),
            CodeViewResponse::Moved
        );
        assert_eq!(
            window.feed(&mut view, &key("S-<right>")),
            CodeViewResponse::Moved
        );
        assert_eq!(view.selected_text(), Some("fn main() {\n\t"));
        assert_eq!(
            window.feed(&mut view, &primary('c')),
            CodeViewResponse::Copied
        );
        assert_eq!(
            window
                .clipboard()
                .read_text(ClipboardKind::Clipboard)
                .as_deref(),
            Some("fn main() {\n\t")
        );
        assert_eq!(
            window.feed(&mut view, &key("<esc>")),
            CodeViewResponse::Moved
        );
        assert_eq!(view.selection(), None);
        assert_eq!(
            window.feed(&mut view, &primary('c')),
            CodeViewResponse::Ignored
        );
    }

    #[test]
    fn test_a_press_places_the_cursor_and_a_drag_selects_past_a_tab() {
        let mut window = TestWindow::new(400, 200);
        let mut view = CodeView::new(SOURCE);
        draw(&window, &mut view);
        let press = ButtonInput::press(PointerButton::Left, cell(&view, 1, TAB_WIDTH));
        assert_eq!(
            window.feed(&mut view, &Input::PointerButton(press)),
            CodeViewResponse::Moved
        );
        assert_eq!(
            view.cursor(),
            13,
            "just past the tab, which takes four cells"
        );
        let to = cell(&view, 1, TAB_WIDTH + 3);
        window.feed(&mut view, &Input::PointerMoved(to));
        let release = ButtonInput::release(PointerButton::Left, to);
        window.feed(&mut view, &Input::PointerButton(release));
        assert_eq!(view.selected_text(), Some("let"));
    }

    #[test]
    fn test_the_gutter_numbers_lines_and_shows_their_marks() {
        let window = TestWindow::new(400, 200);
        let mut view = CodeView::new(SOURCE);
        view.set_marks([(
            1,
            GutterMark {
                color: ThemeToken::Accent,
                icon: Icon::Plus.svg().expect("an icon").clone(),
            },
        )]);
        let text = drawn_text(&draw(&window, &mut view));
        assert!(text.iter().any(|piece| piece == "  1"), "{text:?}");
        assert!(text.iter().any(|piece| piece == "  2"), "{text:?}");
        assert_eq!(drawn_icons(&draw(&window, &mut view)), [Icon::Plus]);
        assert!(
            text.iter().any(|piece| piece == "    let x = 1;"),
            "the tab drawn as spaces"
        );
        view.set_gutter(false);
        let text = drawn_text(&draw(&window, &mut view));
        assert!(!text.iter().any(|piece| piece == "  1"));
    }

    #[test]
    fn test_screen_readers_get_the_lines_in_sight() {
        let window = TestWindow::new(400, 200);
        let mut view = CodeView::new("alpha\nbeta");
        view.set_selection(0..5);
        let mut frame = draw(&window, &mut view);
        view.access(&mut frame, FocusId::new("code"));
        let text = ui_text(&frame, "Code");
        assert!(
            text.contains(r#"MultilineTextInput value="alpha\nbeta""#),
            "{text}"
        );
    }

    #[test]
    fn test_the_selection_and_the_current_line_are_filled() {
        let theme = Theme::dark();
        let mut view = CodeView::new("alpha\nbeta\ngamma");
        view.set_gutter(false);
        view.set_selection(6..10);
        let Some(snapshot) = offscreen::render(300, 120, |frame| {
            frame.clear(Rgba::from(theme.background));
            let bounds = frame.bounds();
            view.draw(frame, bounds, &theme);
        }) else {
            return;
        };
        let drawn = view.drawn.expect("drawn");
        let metrics = drawn.metrics;
        let row_y = |row: f32| drawn.text.y + (row + 0.5) * metrics.height;
        let past_text = drawn.text.x + 8.0 * metrics.width;
        snapshot.assert_pixel(
            past_text,
            row_y(1.0),
            theme.cursor_line,
            "the cursor's line",
        );
        snapshot.assert_pixel(past_text, row_y(2.0), theme.background, "another line");
        assert!(
            snapshot.contains_color(
                Rect::new(drawn.text.x, row_y(1.0) - 2.0, 4.0 * metrics.width, 4.0),
                theme.selection
            ),
            "the selection"
        );
    }

    #[test]
    fn test_a_drag_from_the_selection_takes_its_lines_out_and_a_click_drops_it() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut view = CodeView::new(SOURCE);
        draw(&window, &mut view);
        view.set_focused(true);
        window.feed(&mut view, &primary('a'));
        draw(&window, &mut view);
        let (inside, far) = (cell(&view, 0, 4), cell(&view, 2, 1));
        let press = Input::PointerButton(ButtonInput::press(PointerButton::Left, inside));
        window.feed(&mut view, &press);
        window.take_actions();
        window.feed(&mut view, &Input::PointerMoved(far));
        let actions = window.take_actions();
        let out = actions.into_iter().find_map(|action| match action {
            WindowAction::DragOut(drag) => Some((drag.data, drag.label)),
            _ => None,
        });
        let whole = DragContents::Text(SOURCE.to_owned());
        assert_eq!(out, Some((whole, "fn main() {".to_owned())));
        assert_eq!(view.selected_text(), Some(SOURCE), "kept while it is out");
        let release = Input::PointerButton(ButtonInput::release(PointerButton::Left, inside));
        // Long after the first press, so it is no double press.
        view.clicks = None;
        window.feed(&mut view, &press);
        window.feed(&mut view, &release);
        assert_eq!((view.selected_text(), view.cursor()), (None, 4));
    }
}
