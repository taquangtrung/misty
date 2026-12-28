//! Changing the text of a [`CodeView`]: its editing keys, input methods,
//! text dropped on it, and keeping its lines, rows, highlights, marks, and
//! matches on the text they belong to.

use std::iter;
use std::mem;
use std::ops::Range;

use super::super::super::app::context::EventCx;
use super::super::super::app::ime::{Preedit, PreeditChange};
use super::super::super::base::geometry::{Point, Rect};
use super::super::super::base::key::{Key, KeyCode, Mods};
use super::super::super::input::event::{ImeInput, Input, PointerButton};
use super::super::super::platform::clipboard::{ClipboardKind, HAS_PRIMARY_SELECTION};
use super::super::find::find_all;
use super::super::text_field::line::{Changed, Edit, TextRow};
use super::super::text_field::{edit_by_key, move_by_sight};
use super::{
    CodeView, CodeViewResponse, GutterMark, LINE_FEED, Row, cells_of, cells_to, row_breaks,
};

// ========================================================================
// Data Structures
// ========================================================================

/// The lines a change touched, whole, before it and after.
#[derive(Clone, Copy, Debug)]
struct ChangedLines {
    /// The first, the same in both.
    first: usize,
    /// The last now.
    new_last: usize,
    /// The last before.
    old_last: usize,
    /// Where the last started before.
    old_last_start: usize,
}

// ========================================================================
// CodeView Implementations
// ========================================================================

impl CodeView {
    // --------------------------------------------------------------------
    // Editing
    // --------------------------------------------------------------------

    /// Lets the user change the text (`true`) or only read it, as a view
    /// starts out. The module documentation lists the keys it then takes.
    /// Give input methods the place of its cursor
    /// ([`CodeView::cursor_area`]), so they compose there.
    pub fn set_editable(&mut self, editable: bool) {
        self.editable = editable;
        if !editable {
            self.preedit = None;
        }
    }

    /// Makes `indent` one step of indentation, for Tab and Shift+Tab: some
    /// spaces, four unless set, or a tab.
    pub fn set_indent(&mut self, indent: impl Into<String>) {
        self.indent = indent.into();
    }

    /// Puts `text` in place of the bytes `range` (held to the text and to
    /// characters) as one change the user can undo, in a read-only view
    /// too: a completion taken, a file formatted, a line added to a log.
    /// The cursor goes after it, scrolled into sight; highlights, marks,
    /// and matches stay on the rest of the text.
    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        let start = self.boundary(range.start);
        let end = self.boundary(range.end).max(start);
        self.edit.put(start..end, text);
        self.follow_change();
        self.goal = None;
        self.follow_cursor = true;
    }

    /// The cell of an editable view's cursor as last drawn, for an input
    /// method to compose at ([`ImeFocus::follow`](crate::ImeFocus::follow),
    /// or [`Custom::ime_caret`](crate::view::Custom::ime_caret) in a view
    /// tree); `None` for a read-only view and out of sight.
    pub fn cursor_area(&self) -> Option<Rect> {
        let drawn = self.drawn.filter(|_| self.editable)?;
        let index = self.row_of(self.cursor());
        let at = self.place_at(index, self.cursor_cells(self.row(index)))?;
        let cell = Rect::new(at.x, at.y, drawn.metrics.width, drawn.metrics.height);
        Some(self.flip.caret(cell, 0.0))
    }

    /// Where the cursor before `offset` would be, its top left corner, as
    /// last drawn; `None` out of sight.
    pub(super) fn place_of(&self, offset: usize) -> Option<Point> {
        let index = self.row_of(offset);
        let row = self.row(index);
        self.place_at(index, cells_to(self.row_text(row), offset - row.start))
    }

    /// The top left corner of cell `cells` of the `index`th row, as last
    /// drawn; `None` out of sight.
    fn place_at(&self, index: usize, cells: usize) -> Option<Point> {
        let drawn = self.drawn?;
        let x = cells as f32 * drawn.metrics.width - drawn.offset.x;
        let y = index as f32 * drawn.metrics.height - drawn.offset.y;
        let is_in_sight = (0.0..=drawn.text.width).contains(&x)
            && y > -drawn.metrics.height
            && y < drawn.text.height;
        is_in_sight.then(|| Point::new(drawn.text.x + x, drawn.text.y + y))
    }

    // --------------------------------------------------------------------
    // Keys
    // --------------------------------------------------------------------

    /// Reacts to `key` in an editable view, as the module documentation
    /// lists.
    pub(super) fn edit_by_key(&mut self, key: Key, cx: &mut EventCx<'_>) -> CodeViewResponse {
        let emacs = cx.key_scheme().emacs;
        let is_leaving = mem::take(&mut self.leaving);
        let goal = self.goal.take();
        let before = (self.cursor(), self.edit.anchor());
        let plain = key.mods == Mods::NONE;
        let shift = key.mods == Mods::SHIFT;
        let either = plain || shift;
        let to_text_edge = key.mods == Mods::CTRL || key.mods == Mods::CTRL | Mods::SHIFT;
        let emacs_ctrl = emacs && key.mods == Mods::CTRL;
        let grow = key.mods.contains(Mods::SHIFT) || self.edit.is_marking();
        let line = self.line_of(self.cursor());
        let page = self.page_rows();
        let mut move_rows = |delta: isize| {
            self.goal = goal;
            Some(self.move_rows(delta, grow))
        };
        let edit = match key.code {
            KeyCode::Up if either => move_rows(-1),
            KeyCode::Down if either => move_rows(1),
            KeyCode::PageUp if either => move_rows(-page),
            KeyCode::PageDown if either => move_rows(page),
            KeyCode::Char('p') if emacs_ctrl => move_rows(-1),
            KeyCode::Char('n') if emacs_ctrl => move_rows(1),
            KeyCode::Esc if plain => {
                let has_selection = self.selection().is_some();
                if !self.edit.drop_region() && !has_selection {
                    self.leaving = true;
                    return CodeViewResponse::Ignored;
                }
                Some(self.edit.move_to(self.cursor(), false))
            }
            KeyCode::Tab if either && is_leaving => return CodeViewResponse::Ignored,
            KeyCode::Tab if plain => Some(self.indent()),
            KeyCode::Tab if shift => Some(self.outdent()),
            KeyCode::Enter if plain => Some(self.start_line()),
            KeyCode::Char('c') if key.mods == Mods::PRIMARY => return self.copy(cx.clipboard()),
            KeyCode::Insert if key.mods == Mods::CTRL => return self.copy(cx.clipboard()),
            KeyCode::Home if either => Some(self.move_to_row_edge(false, grow)),
            KeyCode::End if either => Some(self.move_to_row_edge(true, grow)),
            KeyCode::Home if to_text_edge => Some(self.edit.move_to(0, grow)),
            KeyCode::End if to_text_edge => Some(self.edit.move_to(self.text().len(), grow)),
            KeyCode::Char('a') if emacs_ctrl => {
                Some(self.edit.move_to(self.line_starts[line], grow))
            }
            KeyCode::Char('e') if emacs_ctrl => Some(self.edit.move_to(self.line_end(line), grow)),
            KeyCode::Left | KeyCode::Right => {
                let row = self.row(self.row_of(self.cursor()));
                let row = self.text_row(row);
                move_by_sight(&mut self.edit, key, &row)
            }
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
            | KeyCode::PageDown
            | KeyCode::PageUp
            | KeyCode::Tab
            | KeyCode::Up => None,
        };
        let edit = edit.or_else(|| edit_by_key(&mut self.edit, key, emacs, cx.clipboard()));
        let Some(edit) = edit else {
            return CodeViewResponse::Ignored;
        };
        match self.took(edit) {
            CodeViewResponse::Moved if before == (self.cursor(), self.edit.anchor()) => {
                CodeViewResponse::Handled
            }
            response => response,
        }
    }

    /// The response to `edit`, following what it changed and the cursor.
    fn took(&mut self, edit: Edit) -> CodeViewResponse {
        self.follow_cursor = true;
        match edit {
            Edit::Changed => {
                self.follow_change();
                CodeViewResponse::Edited
            }
            Edit::Moved => CodeViewResponse::Moved,
        }
    }

    /// The rows a page key moves: those in sight, at least one.
    fn page_rows(&self) -> isize {
        self.drawn.map_or(1, |drawn| {
            drawn.metrics.rows_in(drawn.text.height).max(1) as isize
        })
    }

    /// `row` as the text's caret motions take it.
    fn text_row(&self, row: Row) -> TextRow {
        TextRow {
            end: row.end,
            start: row.start,
            wrapped: row.end < self.line_end(row.line),
        }
    }

    /// Starts a new line at the cursor, over the selection, with the blanks
    /// the line it leaves starts with.
    fn start_line(&mut self) -> Edit {
        let range = self.replaced();
        let start = self.line_starts[self.line_of(range.start)];
        let line = &self.text()[start..range.start];
        let blanks = line.len() - line.trim_start_matches([' ', '\t']).len();
        let text = [self.edit.line_ending(), &line[..blanks]].concat();
        self.edit.put(range, &text)
    }

    /// The bytes typing replaces: the selection, or none at the cursor.
    fn replaced(&self) -> Range<usize> {
        self.selection()
            .unwrap_or_else(|| self.cursor()..self.cursor())
    }

    /// Indents by a step: every line of a selection over several, or else
    /// the text after the cursor, to where the next step ends.
    fn indent(&mut self) -> Edit {
        let range = self.replaced();
        if self.text()[range.clone()].contains(LINE_FEED) {
            let indent = self.indent.clone();
            return self.reindent(
                |line| match line.trim_end_matches(['\r', '\n']).is_empty() {
                    true => (0, ""),
                    false => (0, &indent),
                },
            );
        }
        let start = self.line_starts[self.line_of(range.start)];
        let step = self.indent.len();
        let text = match self.indent.bytes().all(|byte| byte == b' ') && step > 0 {
            true => " ".repeat(step - cells_of(&self.text()[start..range.start]) % step),
            false => self.indent.clone(),
        };
        self.edit.put(range, &text)
    }

    /// Takes a step of indentation, or what there is of one, off every line
    /// the selection or the cursor is on.
    fn outdent(&mut self) -> Edit {
        let step = cells_of(&self.indent);
        self.reindent(|line| {
            let spaces = line.bytes().take_while(|&byte| byte == b' ').count();
            match line.starts_with('\t') {
                true => (1, ""),
                false => (spaces.min(step), ""),
            }
        })
    }

    /// Changes the start of every line the selection or the cursor is on,
    /// as one change: `change` says for each line how many bytes go and
    /// what takes their place. The selection stays on the text it was on.
    fn reindent<'a>(&mut self, change: impl Fn(&str) -> (usize, &'a str)) -> Edit {
        let range = self.replaced();
        let first = self.line_of(range.start);
        // A selection ending at a line's start has nothing of that line.
        let last = match self.line_of(range.end) {
            last if last > first && self.line_starts[last] == range.end => last - 1,
            last => last,
        };
        let whole = self.line_starts[first]..self.line_end(last);
        let (caret, anchor) = (self.cursor(), self.edit.anchor());
        let mut offsets = [caret, anchor.unwrap_or(caret)];
        let mut text = String::with_capacity(whole.len());
        for line in first..=last {
            let start = self.line_starts[line];
            let end = match line == last {
                true => whole.end,
                false => self.line_starts[line + 1],
            };
            let (removed, added) = change(&self.text()[start..end]);
            text.push_str(added);
            text.push_str(&self.text()[start + removed..end]);
            for (offset, old) in iter::zip(&mut offsets, [caret, anchor.unwrap_or(caret)]) {
                if old > start {
                    *offset = *offset + added.len() - removed.min(old - start);
                }
            }
        }
        if text == self.text()[whole.clone()] {
            return Edit::Moved;
        }
        self.edit.put(whole, &text);
        let [caret, anchor] = offsets;
        self.edit.move_to(anchor, false);
        self.edit.move_to(caret, true);
        Edit::Changed
    }

    // --------------------------------------------------------------------
    // Input methods and the pointer
    // --------------------------------------------------------------------

    /// Reacts to an input method: what it composes shows at the cursor, and
    /// what it commits is typed.
    pub(super) fn compose(&mut self, ime: &ImeInput) -> CodeViewResponse {
        match Preedit::apply(&mut self.preedit, ime) {
            PreeditChange::Changed => {
                self.follow_cursor = true;
                CodeViewResponse::Handled
            }
            PreeditChange::Commit(text) => {
                let edit = self.edit.insert(&text);
                self.took(edit)
            }
            PreeditChange::Unchanged => CodeViewResponse::Ignored,
        }
    }

    /// Reacts to text from elsewhere, dropped on an editable view, dragged
    /// over it, or pasted with the middle button where a system has a
    /// primary selection; `None` for any other input.
    pub(super) fn take_text(
        &mut self,
        input: &Input,
        cx: &mut EventCx<'_>,
    ) -> Option<CodeViewResponse> {
        let text = self.drawn.filter(|_| self.editable)?.text;
        match input {
            Input::PointerButton(button)
                if HAS_PRIMARY_SELECTION
                    && button.button == PointerButton::Middle
                    && button.pressed
                    && text.contains(button.position) =>
            {
                let offset = self.offset_at(button.position)?;
                let Some(pasted) = cx.clipboard().read_text(ClipboardKind::Primary) else {
                    return Some(CodeViewResponse::Handled);
                };
                self.edit.move_to(offset, false);
                let edit = self.edit.insert(&pasted);
                Some(self.took(edit))
            }
            Input::TextDropped(dropped) => {
                let point = dropped.position.filter(|&point| text.contains(point))?;
                Some(self.take_drop(self.offset_at(point)?, &dropped.text))
            }
            Input::PointerLeft => {
                self.text_drag.land_at(None, cx);
                None
            }
            Input::PointerMoved(point) => {
                let landing = (cx.is_text_dragged_over() && text.contains(*point))
                    .then(|| self.offset_at(*point))
                    .flatten();
                self.text_drag.land_at(landing, cx);
                None
            }
            Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::FileHovered(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::Key(_)
            | Input::KeyReleased(_)
            | Input::PointerButton(_)
            | Input::Wheel(_) => None,
        }
    }

    /// Takes `text`, dropped at `offset`, and selects it: its own selection
    /// is moved there, anything else is typed.
    fn take_drop(&mut self, mut offset: usize, text: &str) -> CodeViewResponse {
        let selection = self.selection();
        let is_moved = self
            .text_drag
            .is_moved_by_drop(text, self.edit.selected_text());
        if let Some(selection) = selection.filter(|_| is_moved) {
            if (selection.start..=selection.end).contains(&offset) {
                return CodeViewResponse::Handled;
            }
            self.edit.delete_backward();
            if offset > selection.end {
                offset -= selection.len();
            }
        }
        self.edit.move_to(offset, false);
        let edit = self.edit.insert(text);
        let end = self.cursor();
        self.edit.move_to(offset, false);
        self.edit.move_to(end, true);
        self.took(edit)
    }

    // --------------------------------------------------------------------
    // Following a change
    // --------------------------------------------------------------------

    /// Brings all that is kept about the text up to its last change,
    /// measuring only the lines the change touched.
    pub(super) fn follow_change(&mut self) {
        let Some(changed) = self.edit.take_changed() else {
            return;
        };
        let lines = self.follow_lines(changed);
        self.follow_rows(lines);
        self.follow_highlights(changed);
        self.follow_marks(changed, lines);
        self.follow_matches(changed, lines);
    }

    /// Finds the lines `changed` made, measures them, and moves those after.
    fn follow_lines(&mut self, changed: Changed) -> ChangedLines {
        let first = self.line_of(changed.start);
        let old_last = self.line_of(changed.old_end);
        let old_last_start = self.line_starts[old_last];
        let from = self.line_starts[first];
        let starts: Vec<usize> = self.text()[from..changed.new_end]
            .match_indices(LINE_FEED)
            .map(|(at, _)| from + at + 1)
            .collect();
        let new_last = first + starts.len();
        for start in &mut self.line_starts[old_last + 1..] {
            *start = changed.moved(*start);
        }
        self.line_starts.splice(first + 1..=old_last, starts);
        let cells: Vec<usize> = (first..=new_last)
            .map(|line| cells_of(self.line_text(line)))
            .collect();
        self.line_cells.splice(first..=old_last, cells);
        self.max_cells = self.widest_line();
        ChangedLines {
            first,
            new_last,
            old_last,
            old_last_start,
        }
    }

    /// Counts the rows of the changed `lines` when wrapped, and moves those
    /// after.
    fn follow_rows(&mut self, lines: ChangedLines) {
        let Some(mut rows) = self.rows.take() else {
            return;
        };
        let mut row = rows.starts[lines.first];
        let ends: Vec<usize> = (lines.first..=lines.new_last)
            .map(|line| {
                row += row_breaks(self.line_text(line), rows.cols).len();
                row
            })
            .collect();
        let old_end = rows.starts[lines.old_last + 1];
        for start in &mut rows.starts[lines.old_last + 2..] {
            *start = *start - old_end + row;
        }
        rows.starts
            .splice(lines.first + 1..=lines.old_last + 1, ends);
        self.rows = Some(rows);
    }

    /// Moves the highlights with their text; one the change was made inside
    /// takes it in, and one it cut keeps what is left.
    fn follow_highlights(&mut self, changed: Changed) {
        let first = self
            .highlights
            .partition_point(|highlight| highlight.range.end <= changed.start);
        let mut index = 0;
        self.highlights.retain_mut(|highlight| {
            index += 1;
            if index <= first {
                return true;
            }
            let range = &mut highlight.range;
            range.start = match range.start {
                start if start >= changed.old_end => changed.moved(start),
                start if start <= changed.start => start,
                _ => changed.new_end,
            };
            range.end = match range.end {
                end if end >= changed.old_end => changed.moved(end),
                _ => changed.start,
            };
            range.start < range.end
        });
    }

    /// Moves the marks with their lines, dropping those of lines gone.
    fn follow_marks(&mut self, changed: Changed, lines: ChangedLines) {
        // Whether the last line touched is whole, only moved, and whether
        // nothing is left of the first.
        let is_last_whole = changed.old_end == lines.old_last_start;
        let is_first_gone =
            changed.start == self.line_starts[lines.first] && lines.old_last > lines.first;
        let follow = |(line, mark): (usize, GutterMark)| {
            let line = match line {
                line if line > lines.old_last || (line == lines.old_last && is_last_whole) => {
                    line - lines.old_last + lines.new_last
                }
                line if line < lines.first || (line == lines.first && !is_first_gone) => line,
                _ => return None,
            };
            Some((line, mark))
        };
        self.marks = mem::take(&mut self.marks)
            .into_iter()
            .filter_map(follow)
            .collect();
    }

    /// Searches the changed `lines` again and moves the matches after them.
    fn follow_matches(&mut self, changed: Changed, lines: ChangedLines) {
        let Some(mut find) = self.find.take() else {
            return;
        };
        // What is searched for may cross lines, so then all are searched.
        let (start, end) = match find.query().contains(LINE_FEED) {
            true => (0, self.text().len()),
            // Line endings too, as the change may be in one.
            false => {
                let next = self.line_starts.get(lines.new_last + 1).copied();
                let end = next.unwrap_or(self.text().len());
                (self.line_starts[lines.first], end)
            }
        };
        let mut found = find_all(
            &self.text()[start..end],
            find.query(),
            find.is_case_sensitive(),
        );
        for found in &mut found {
            *found = start + found.start..start + found.end;
        }
        let old_end = end - changed.new_end + changed.old_end;
        find.follow(start..old_end, end, found);
        self.find = Some(find);
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::widget::Widget;
    use crate::base::color::Rgb;
    use crate::base::key::parse_key;
    use crate::base::styled::{StyledText, TextColor};
    use crate::base::syntax::SyntaxColors;
    use crate::base::theme::{Theme, ThemeToken};
    use crate::input::event::{ButtonInput, Composition, TextInput};
    use crate::render::icon::Icon;
    use crate::testing::TestWindow;
    use crate::widgets::code_view::{Highlight, TAB_WIDTH};

    /// An editable, focused view of `text`, and the window it was drawn in.
    fn editor(text: &str) -> (CodeView, TestWindow) {
        let window = TestWindow::keyboard_first(400, 200);
        let mut view = CodeView::new(text);
        view.set_editable(true);
        view.set_focused(true);
        draw(&window, &mut view);
        (view, window)
    }

    fn draw(window: &TestWindow, view: &mut CodeView) {
        let mut frame = window.frame();
        let bounds = frame.bounds();
        view.draw(&mut frame, bounds, &Theme::dark());
    }

    /// Presses `specs` in turn, returning the last response.
    fn press(view: &mut CodeView, window: &mut TestWindow, specs: &[&str]) -> CodeViewResponse {
        let mut response = CodeViewResponse::Ignored;
        for spec in specs {
            let key = parse_key(spec).expect("a valid key");
            response = window.feed(view, &Input::Key(key));
            assert_follows(view);
        }
        response
    }

    /// Checks what the view kept up by itself against a view made anew.
    fn assert_follows(view: &CodeView) {
        let mut anew = CodeView::new(view.text());
        assert_eq!(view.line_starts, anew.line_starts, "{:?}", view.text());
        assert_eq!(view.line_cells, anew.line_cells);
        assert_eq!(view.max_cells, anew.max_cells);
        if let Some(rows) = &view.rows {
            anew.count_rows(rows.cols);
            assert_eq!(view.rows, anew.rows, "{:?}", view.text());
        }
        if let Some(find) = &view.find {
            let matches = find_all(view.text(), find.query(), find.is_case_sensitive());
            assert_eq!(find.matches(), matches, "{:?}", view.text());
        }
        let text = view.text();
        let mut end = 0;
        for Highlight { range, .. } in &view.highlights {
            assert!(range.start >= end && range.start < range.end, "{range:?}");
            assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
            end = range.end;
        }
    }

    #[test]
    fn test_every_kind_of_change_keeps_lines_rows_and_matches_right() {
        for query in ["ab", "b\na"] {
            let (mut view, window) = editor("ab\n\n\tab ab wörd ab\nab\r\nlast ab");
            view.set_wrap(true);
            draw(&window, &mut view);
            view.count_rows(5);
            view.set_find(query, true);
            // Every span of the text put over by nothing, a word, and lines.
            let mut seed = 7_usize;
            for step in 0..400 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
                let len = view.text().len();
                let start = seed / 7 % (len + 1);
                let end = start + seed / 31 % 9;
                let text = ["", "ab", "\n", "a\n\nb\tab", "漢b\n"][step % 5];
                view.replace(start..end, text);
                assert_follows(&view);
            }
            while view.edit.undo() == Edit::Changed {
                view.follow_change();
                assert_follows(&view);
            }
            assert_eq!(view.text(), "ab\n\n\tab ab wörd ab\nab\r\nlast ab");
        }
    }

    #[test]
    fn test_a_carriage_return_typed_while_searching_keeps_the_matches() {
        let (mut view, mut window) = editor("ab");
        view.set_find("a", false);
        let typed = Input::Ime(ImeInput::Commit("\ra\r".to_owned()));
        view.set_cursor(2);
        window.feed(&mut view, &typed);
        assert_eq!((view.text(), view.match_count()), ("ab\ra\r", 2));
    }

    #[test]
    fn test_a_read_only_view_keeps_its_text() {
        let (mut view, mut window) = editor("one\ntwo");
        view.set_editable(false);
        press(&mut view, &mut window, &["x", "<cr>", "<bs>", "<tab>"]);
        let commit = Input::Ime(ImeInput::Commit("é".to_owned()));
        assert_eq!(window.feed(&mut view, &commit), CodeViewResponse::Ignored);
        assert_eq!(view.text(), "one\ntwo");
        assert_eq!(view.cursor_area(), None);
    }

    #[test]
    fn test_enter_keeps_the_indentation_and_the_line_endings() {
        let (mut view, mut window) = editor("\t  a b\r\nc");
        view.set_cursor(5);
        assert_eq!(
            press(&mut view, &mut window, &["<cr>"]),
            CodeViewResponse::Edited
        );
        assert_eq!(view.text(), "\t  a \r\n\t  b\r\nc");
        view.set_cursor(1);
        press(&mut view, &mut window, &["<cr>"]);
        assert_eq!(
            view.text(),
            "\t\r\n\t  a \r\n\t  b\r\nc",
            "only the blanks before the cursor"
        );
    }

    #[test]
    fn test_tab_fills_to_the_next_step_and_indents_a_selection_whole() {
        let (mut view, mut window) = editor("ab\n\ncd\nef");
        view.set_cursor(1);
        press(&mut view, &mut window, &["<tab>"]);
        assert_eq!(view.text(), "a   b\n\ncd\nef");
        view.set_selection(2..10);
        press(&mut view, &mut window, &["<tab>"]);
        assert_eq!(
            view.text(),
            "    a   b\n\n    cd\nef",
            "neither an empty line nor the one the selection only reaches"
        );
        assert_eq!(view.selection(), Some(6..18), "on the text it was on");
        press(&mut view, &mut window, &["S-<tab>", "S-<tab>"]);
        assert_eq!(view.text(), "a   b\n\ncd\nef");
        press(&mut view, &mut window, &["C-/", "C-/"]);
        assert_eq!(view.text(), "a   b\n\ncd\nef", "each step one change");
        view.set_indent("\t");
        view.set_cursor(0);
        press(&mut view, &mut window, &["<tab>", "S-<tab>", "<tab>"]);
        assert_eq!(view.text(), "\ta   b\n\ncd\nef");
    }

    #[test]
    fn test_esc_then_tab_leaves_the_view() {
        let (mut view, mut window) = editor("ab");
        press(&mut view, &mut window, &["S-<right>"]);
        assert_eq!(
            press(&mut view, &mut window, &["<esc>"]),
            CodeViewResponse::Moved,
            "the selection first"
        );
        let left = press(&mut view, &mut window, &["<esc>", "<tab>"]);
        assert_eq!((left, view.text()), (CodeViewResponse::Ignored, "ab"));
        let typed = press(&mut view, &mut window, &["<esc>", "<right>", "<tab>"]);
        assert_eq!(typed, CodeViewResponse::Edited, "only right after Esc");
    }

    #[test]
    fn test_up_and_down_keep_the_cell_across_tabs_and_short_lines() {
        let (mut view, mut window) = editor("abcdef\n\tx\n\nabcdef");
        view.set_cursor(5);
        press(&mut view, &mut window, &["<down>"]);
        assert_eq!(view.cursor(), 9, "past the tab and the x");
        press(&mut view, &mut window, &["<down>", "<down>"]);
        assert_eq!(view.cursor(), 16, "the cell it set out from");
        press(&mut view, &mut window, &["<down>"]);
        assert_eq!(view.cursor(), view.text().len());
        assert_eq!(
            press(&mut view, &mut window, &["<down>"]),
            CodeViewResponse::Handled,
            "never left to move the focus"
        );
    }

    #[test]
    fn test_highlights_and_marks_stay_on_their_text() {
        let (mut view, _window) = editor("let a = 1;\nlet b = 2;\nlet c = 3;\n");
        let mark = |icon: Icon| GutterMark {
            color: ThemeToken::Accent,
            icon: icon.svg().expect("an icon").clone(),
        };
        view.set_highlights(vec![
            Highlight::new(0..3, "keyword"),
            Highlight::new(11..14, "keyword"),
            Highlight::new(22..25, "keyword"),
        ]);
        view.set_marks([
            (0, mark(Icon::Plus)),
            (1, mark(Icon::Minus)),
            (2, mark(Icon::Dot)),
        ]);
        let shown = |view: &CodeView| -> (Vec<String>, Vec<(usize, GutterMark)>) {
            let highlights = view.highlights.iter();
            let marks = view.marks.iter();
            (
                highlights
                    .map(|highlight| view.text()[highlight.range.clone()].to_owned())
                    .collect(),
                marks.map(|(line, mark)| (*line, mark.clone())).collect(),
            )
        };
        view.replace(11..11, "\n");
        let (texts, marks) = shown(&view);
        assert_eq!(texts, ["let", "let", "let"]);
        assert_eq!(
            marks,
            [
                (0, mark(Icon::Plus)),
                (2, mark(Icon::Minus)),
                (3, mark(Icon::Dot))
            ]
        );
        view.replace(13..13, "XX");
        assert_eq!(shown(&view).0, ["let", "lXXet", "let"], "made inside one");
        view.replace(12..25, "");
        let (texts, marks) = shown(&view);
        assert_eq!(texts, ["let", "let"], "a whole line gone");
        assert_eq!(marks, [(0, mark(Icon::Plus)), (2, mark(Icon::Dot))]);
    }

    #[test]
    fn test_what_an_input_method_composes_shows_at_the_cursor() {
        let (mut view, mut window) = editor("\tab");
        let theme = Theme {
            syntax: SyntaxColors::new().with("string", Rgb::new(255, 0, 0)),
            ..Theme::dark()
        };
        view.set_highlights(vec![Highlight::new(1..3, "string")]);
        view.set_cursor(2);
        let before = view.cursor_area().expect("in sight");
        let compose = |text: &str| {
            Input::Ime(ImeInput::Preedit(Composition {
                cursor: Some((text.len(), text.len())),
                text: text.to_owned(),
            }))
        };
        window.feed(&mut view, &compose("ê"));
        let styled: StyledText = view.styled(view.row(0), &theme);
        let texts: Vec<&str> = styled.spans().iter().map(|span| &*span.text).collect();
        assert_eq!(texts, ["    ", "a", "ê", "b"]);
        assert!(matches!(styled.spans()[3].color, TextColor::Rgba(_)));
        let after = view.cursor_area().expect("in sight");
        assert_eq!(after.x - before.x, before.width, "past what it composes");
        assert_eq!(view.text(), "\tab", "not typed yet");
        let commit = Input::Ime(ImeInput::Commit("ê".to_owned()));
        assert_eq!(window.feed(&mut view, &commit), CodeViewResponse::Edited);
        assert_eq!((view.text(), view.cursor()), ("\taêb", 4));
    }

    #[test]
    fn test_a_double_press_selects_a_word_and_a_triple_press_the_line() {
        let (mut view, mut window) = editor("\tone two\nthree");
        let at = view.place_of(6).expect("in sight");
        let point = Point::new(at.x + 2.0, at.y + 2.0);
        for (count, selected) in [(1, None), (2, Some("two")), (3, Some("\tone two"))] {
            let press = ButtonInput::press(PointerButton::Left, point);
            window.feed(&mut view, &Input::PointerButton(press));
            let release = ButtonInput::release(PointerButton::Left, point);
            window.feed(&mut view, &Input::PointerButton(release));
            assert_eq!(view.selected_text(), selected, "press {count}");
        }
    }

    #[test]
    fn test_the_cursor_goes_the_way_of_the_arrow_after_a_tab_in_right_to_left_text() {
        let word = "שלום";
        let (mut view, mut window) = editor(&format!("ab\t{word}"));
        let mut places = Vec::new();
        view.set_cursor(0);
        for _ in 0..=TAB_WIDTH {
            places.push(view.cursor_area().expect("in sight").x);
            press(&mut view, &mut window, &["<right>"]);
        }
        assert!(
            places.windows(2).all(|pair| pair[0] < pair[1]),
            "{places:?}"
        );
        let at = view.place_of(3 + 2).expect("in sight");
        assert_eq!(
            view.offset_at(Point::new(at.x - 1.0, at.y + 2.0)),
            Some(3 + 2),
            "a press lands where the cursor shows"
        );
    }

    #[test]
    fn test_typing_at_the_bottom_and_the_right_edge_keeps_the_cursor_in_sight() {
        let (mut view, mut window) = editor(&"line\n".repeat(50));
        press(&mut view, &mut window, &["C-<end>"]);
        window.feed(&mut view, &Input::Ime(ImeInput::Commit("x".repeat(200))));
        press(&mut view, &mut window, &["<cr>", "a", "C-p", "C-e"]);
        draw(&window, &mut view);
        let target = view.scroll.target();
        view.scroll.scroll_to(target);
        draw(&window, &mut view);
        let cursor = view.cursor_area().expect("in sight");
        let text = view.drawn.expect("drawn").text;
        assert!(cursor.x + cursor.width <= text.x + text.width, "{cursor:?}");
        assert!(cursor.y + cursor.height <= text.y + text.height);
    }

    #[test]
    fn test_text_dropped_lands_and_the_views_own_selection_moves() {
        let (mut view, mut window) = editor("one two\n");
        let point = |view: &CodeView, offset| {
            let at = view.place_of(offset).expect("in sight");
            Point::new(at.x + 1.0, at.y + 2.0)
        };
        let drop = |at: Point, text: &str| {
            Input::TextDropped(TextInput {
                position: Some(at),
                text: text.to_owned(),
            })
        };
        let at = point(&view, 4);
        assert_eq!(
            window.feed(&mut view, &drop(at, "a\r\nb ")),
            CodeViewResponse::Edited
        );
        assert_eq!(view.text(), "one a\nb two\n", "in the text's line endings");
        assert_eq!(view.selected_text(), Some("a\nb "));
        assert_follows(&view);
        draw(&window, &mut view);
        let press = ButtonInput::press(PointerButton::Left, point(&view, 5));
        window.feed(&mut view, &Input::PointerButton(press));
        let end = point(&view, 11);
        window.feed(&mut view, &Input::PointerMoved(end));
        window.feed(&mut view, &drop(end, "a\nb "));
        assert_eq!(view.text(), "one twoa\nb \n", "moved, not copied");
        assert_follows(&view);
    }
}
