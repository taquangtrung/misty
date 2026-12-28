//! The text of a field, [`LineEdit`]: text, a caret, and a selection
//! between the caret and an anchor, changed by the edits every text field
//! makes, with undo and a kill ring every field of the thread shares, as
//! Emacs's is one for all its buffers. One line for a
//! [`TextField`](super::TextField), or several, split by line feeds, for a
//! [`TextArea`](super::super::text_area::TextArea) and, tabs and all, a
//! [`CodeView`](super::super::code_view::CodeView). No keys, clipboard, or
//! drawing: the widget around it brings those.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::ops::Range;

use super::super::super::base::bidi::{self, VisualRow};

// ========================================================================
// Constants
// ========================================================================

/// The most changes undo remembers; older ones are forgotten.
const MAX_UNDO: usize = 1000;

/// What ends a line of a multiline text.
const LINE_FEED: &str = "\n";

/// What ends a line of a text from Windows, which the caret never splits.
const CARRIAGE_RETURN_LINE_FEED: &str = "\r\n";

/// The radix of a count's digits.
const DECIMAL: usize = 10;

/// The largest count a command runs with, so a long run of digits cannot
/// stall the window.
const MAX_COUNT: usize = 1000;

/// The most kills the kill ring keeps; older ones are forgotten.
const MAX_KILLS: usize = 16;

// ========================================================================
// Statics
// ========================================================================

thread_local! {
    /// The texts kills took, the newest first, for a yank and a yank pop:
    /// one ring for every field of the thread.
    static KILLS: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
}

// ========================================================================
// Data Structures
// ========================================================================

/// The text of a field, the caret in it, and the selected part.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct LineEdit {
    /// Where the selection started, as a byte offset; `None` when nothing
    /// is selected. Never equal to the caret.
    anchor: Option<usize>,
    /// The caret, as a byte offset into `text` on a char boundary.
    caret: usize,
    /// What changed since [`LineEdit::take_changed`] was last asked.
    changed: Option<Changed>,
    /// How many times the next command runs, as `M-` and digits gave it.
    count: Option<usize>,
    /// Which characters the text may hold.
    keeps: Keeps,
    /// What the last change was, so typed characters undo together, kills
    /// in a row join into one, and a yank pop follows only a yank. Any
    /// motion clears it.
    last: Option<ChangeKind>,
    /// Whether the region is active: the mark set (`C-SPC`), the motions
    /// grow the selection from it until an edit or `C-g`.
    marking: bool,
    /// Whether `C-x` was pressed with the region active, for the key after
    /// it.
    prefix: bool,
    /// The changes undone, to make again with redo, the newest last.
    redo: Vec<Step>,
    /// The text.
    text: String,
    /// The changes made, to take back with undo, the newest last.
    undo: VecDeque<Step>,
    /// The bytes the last yank or yank pop put in; read only while `last`
    /// is a yank.
    yanked: Range<usize>,
}

/// Which characters a [`LineEdit`] keeps of the text it is given.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Keeps {
    /// Every one, control characters included.
    All,
    /// All but control characters.
    #[default]
    Line,
    /// All but control characters other than line feeds.
    Lines,
}

/// The part of a text one or more changes in a row touched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Changed {
    /// Where it ends in the text as it is now.
    pub(crate) new_end: usize,
    /// Where it ended in the text before.
    pub(crate) old_end: usize,
    /// Where it starts in both.
    pub(crate) start: usize,
}

/// The part of a text one row of a widget shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TextRow {
    /// Where it ends, before any line feed.
    pub(crate) end: usize,
    /// Where it starts.
    pub(crate) start: usize,
    /// Whether its line goes on in the next row.
    pub(crate) wrapped: bool,
}

/// What a change to a [`LineEdit`] did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Edit {
    /// The text changed.
    Changed,
    /// Only the caret or the selection moved, or the edit had nothing to
    /// do.
    Moved,
}

/// Which kind of change, for merging typed characters into one undo step,
/// kills in a row into one kill, and allowing a yank pop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ChangeKind {
    /// A kill, which the next kill in a row joins.
    Kill,
    /// Anything else: a deletion, a paste, a transposition.
    Other,
    /// Characters typed one at a time.
    Typing,
    /// A yank or a yank pop, which a yank pop may replace.
    Yank,
}

/// One change of the text, to take back and to make again.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Step {
    /// The caret before it.
    caret: usize,
    /// The text it put in.
    inserted: String,
    /// The text it took out.
    removed: String,
    /// Where it was made.
    start: usize,
}

/// How [`LineEdit::change_case`] changes a word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Case {
    /// The first letter or digit upper case, the rest lower.
    Capitalize,
    /// All lower case.
    Lower,
    /// All upper case.
    Upper,
}

/// What kind of character, for words and double clicks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CharClass {
    /// A line feed, which a double click never selects across.
    Break,
    /// Punctuation and symbols.
    Other,
    /// Spaces.
    Space,
    /// Letters, digits, and underscores.
    Word,
}

// ========================================================================
// LineEdit Implementations
// ========================================================================

impl LineEdit {
    // --------------------------------------------------------------------
    // Reading
    // --------------------------------------------------------------------

    /// A line holding `text` (line breaks and control characters left out)
    /// with the caret at its end.
    pub(crate) fn with_text(text: &str) -> Self {
        Self::from_text(text, Keeps::Line)
    }

    /// Lines holding `text` (control characters but line feeds left out)
    /// with the caret at its end.
    pub(crate) fn multiline(text: &str) -> Self {
        Self::from_text(text, Keeps::Lines)
    }

    /// Lines holding `text` as it is, control characters and all, with the
    /// caret at its start.
    pub(crate) fn verbatim(text: String) -> Self {
        Self {
            keeps: Keeps::All,
            text,
            ..Self::default()
        }
    }

    /// Text holding what `keeps` keeps of `text`, the caret at its end.
    fn from_text(text: &str, keeps: Keeps) -> Self {
        let text = clean(text, keeps);
        Self {
            caret: text.len(),
            keeps,
            text,
            ..Self::default()
        }
    }

    /// The text.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// The caret, as a byte offset.
    pub(crate) fn caret(&self) -> usize {
        self.caret
    }

    /// The selected bytes, or `None` when nothing is selected.
    pub(crate) fn selection(&self) -> Option<Range<usize>> {
        self.anchor
            .map(|anchor| anchor.min(self.caret)..anchor.max(self.caret))
    }

    /// The selection's anchor, or `None` when nothing is selected.
    pub(crate) fn anchor(&self) -> Option<usize> {
        self.anchor
    }

    /// The selected text, or `None` when nothing is selected.
    pub(crate) fn selected_text(&self) -> Option<&str> {
        self.selection().map(|range| &self.text[range])
    }

    /// The cells left of the caret before byte offset `offset` of a text of
    /// one line.
    pub(crate) fn cells_to(&self, offset: usize) -> usize {
        bidi::cells_to(&self.text, offset)
    }

    /// The char boundary nearest `cells` cells from the left of a text of
    /// one line.
    pub(crate) fn offset_at_cells(&self, cells: f32) -> usize {
        bidi::offset_at_cells(&self.text, cells)
    }

    // --------------------------------------------------------------------
    // Moving
    // --------------------------------------------------------------------

    /// Moves the caret to byte offset `offset`, extending the selection
    /// from where the caret was when `extend`, else dropping it.
    pub(crate) fn move_to(&mut self, offset: usize, extend: bool) -> Edit {
        self.anchor = match extend {
            true => Some(self.anchor.unwrap_or(self.caret)),
            false => None,
        };
        self.caret = self.outside_ending(offset);
        if self.anchor == Some(self.caret) {
            self.anchor = None;
        }
        self.last = None;
        Edit::Moved
    }

    /// Moves one character left; without `extend`, a selection collapses
    /// to its start instead.
    pub(crate) fn move_left(&mut self, extend: bool) -> Edit {
        match (self.selection(), extend) {
            (Some(range), false) => self.move_to(range.start, false),
            _ => self.move_to(self.previous_boundary(self.caret), extend),
        }
    }

    /// Moves one character right; without `extend`, a selection collapses
    /// to its end instead.
    pub(crate) fn move_right(&mut self, extend: bool) -> Edit {
        match (self.selection(), extend) {
            (Some(range), false) => self.move_to(range.end, false),
            _ => self.move_to(self.next_boundary(self.caret), extend),
        }
    }

    /// Moves to the start of the word before the caret.
    pub(crate) fn move_word_left(&mut self, extend: bool) -> Edit {
        self.move_to(self.word_start_before(self.caret), extend)
    }

    /// Moves to the end of the word after the caret.
    pub(crate) fn move_word_right(&mut self, extend: bool) -> Edit {
        self.move_to(self.word_end_after(self.caret), extend)
    }

    /// Moves the caret to the place right of it, or left, on a line holding
    /// right-to-left text, where that is not always the next character; past
    /// the edge of `row`, which shows part of the line, on to the row the
    /// line reads on in. Without `extend`, a selection collapses to its end
    /// on that side instead. `None` on any other line.
    pub(crate) fn move_by_sight(
        &mut self,
        to_right: bool,
        extend: bool,
        row: &TextRow,
    ) -> Option<Edit> {
        let (start, shown) = self.shown_row(row)?;
        let cells = |offset: usize| shown.cells_to(offset.clamp(row.start, row.end) - start);
        if let (Some(range), false) = (self.selection(), extend) {
            let is_start_left = match cells(range.start).cmp(&cells(range.end)) {
                Ordering::Less => true,
                Ordering::Equal => !shown.is_rtl(),
                Ordering::Greater => false,
            };
            let offset = match is_start_left != to_right {
                true => range.start,
                false => range.end,
            };
            return Some(self.move_to(offset, false));
        }
        let last = match row.wrapped {
            true => self.previous_boundary(row.end).max(row.start),
            false => row.end,
        };
        let offset = match shown.step(self.caret - start, last - start, to_right) {
            Some(offset) => start + offset,
            None if to_right == shown.is_rtl() => self.previous_boundary(row.start),
            None if row.wrapped => row.end,
            None => self.next_boundary(row.end),
        };
        Some(self.move_to(offset, extend))
    }

    /// Moves the caret a word to the right, or to the left, on a line
    /// holding right-to-left text, as the line reads. `None` on any other
    /// line.
    pub(crate) fn move_word_by_sight(
        &mut self,
        to_right: bool,
        extend: bool,
        row: &TextRow,
    ) -> Option<Edit> {
        let (_, shown) = self.shown_row(row)?;
        Some(match to_right == shown.is_rtl() {
            true => self.move_word_left(extend),
            false => self.move_word_right(extend),
        })
    }

    /// The start of the line `row` shows part of, and how the row shows;
    /// `None` without right-to-left text in the line.
    fn shown_row(&self, row: &TextRow) -> Option<(usize, VisualRow)> {
        let start = self.line_start(row.start);
        let line = &self.text[start..self.line_end(row.start)];
        bidi::has_rtl(line)
            .then(|| VisualRow::new(line, row.start - start..row.end - start))
            .map(|shown| (start, shown))
    }

    /// Selects the whole text, the caret at its end.
    pub(crate) fn select_all(&mut self) -> Edit {
        self.move_to(0, false);
        self.move_to(self.text.len(), true)
    }

    /// Selects the run of characters of one kind around byte offset
    /// `offset` (a word, spaces, or punctuation), as a double click does.
    pub(crate) fn select_word_at(&mut self, offset: usize) -> Edit {
        let target = self.text[offset..]
            .chars()
            .next()
            .or_else(|| self.text[..offset].chars().next_back())
            .map(CharClass::of);
        let Some(target) = target else {
            return Edit::Moved;
        };
        let start = self.text[..offset]
            .char_indices()
            .rev()
            .take_while(|&(_, c)| CharClass::of(c) == target)
            .last()
            .map_or(offset, |(index, _)| index);
        let end = self.text[offset..]
            .char_indices()
            .find(|&(_, c)| CharClass::of(c) != target)
            .map_or(self.text.len(), |(index, _)| offset + index);
        self.move_to(start, false);
        self.move_to(end, true)
    }

    // --------------------------------------------------------------------
    // Changing
    // --------------------------------------------------------------------

    /// Replaces the whole text with `text` (control characters left out,
    /// line feeds too on one line), the caret at its end; forgets undo.
    pub(crate) fn set_text(&mut self, text: &str) {
        *self = Self::from_text(text, self.keeps);
    }

    /// Types `c` at the caret, over the selection.
    pub(crate) fn type_char(&mut self, c: char) -> Edit {
        if c.is_control() {
            return Edit::Moved;
        }
        self.replace_selection(c.encode_utf8(&mut [0; 4]), ChangeKind::Typing)
    }

    /// Starts a new line at the caret, over the selection, as its own undo
    /// step; nothing on one line.
    pub(crate) fn insert_newline(&mut self) -> Edit {
        match self.keeps {
            Keeps::All | Keeps::Lines => {
                self.replace_selection(self.line_ending(), ChangeKind::Other)
            }
            Keeps::Line => Edit::Moved,
        }
    }

    /// Inserts `text` at the caret over the selection, leaving out control
    /// characters (and line feeds, which one line cannot hold), and moves
    /// the caret past it. A text keeping every character takes it whole,
    /// its lines ended as the others are.
    pub(crate) fn insert(&mut self, text: &str) -> Edit {
        let typed = match self.keeps {
            Keeps::All => text
                .replace(CARRIAGE_RETURN_LINE_FEED, LINE_FEED)
                .replace(LINE_FEED, self.line_ending()),
            Keeps::Line | Keeps::Lines => clean(text, self.keeps),
        };
        if typed.is_empty() {
            return Edit::Moved;
        }
        self.replace_selection(&typed, ChangeKind::Other)
    }

    /// Puts `text` in place of the bytes `range`, the caret after it.
    pub(crate) fn put(&mut self, range: Range<usize>, text: &str) -> Edit {
        match range.is_empty() && text.is_empty() {
            true => Edit::Moved,
            false => self.splice(range, text, ChangeKind::Other),
        }
    }

    /// What changed since this was last asked, or `None` when nothing did.
    pub(crate) fn take_changed(&mut self) -> Option<Changed> {
        self.changed.take()
    }

    /// Deletes the selection, or the character before the caret.
    pub(crate) fn delete_backward(&mut self) -> Edit {
        let range = self
            .selection()
            .unwrap_or(self.previous_boundary(self.caret)..self.caret);
        self.delete(range, ChangeKind::Other)
    }

    /// Deletes the selection, or the character after the caret.
    pub(crate) fn delete_forward(&mut self) -> Edit {
        let range = self
            .selection()
            .unwrap_or(self.caret..self.next_boundary(self.caret));
        self.delete(range, ChangeKind::Other)
    }

    /// Kills (deletes, keeping on the kill ring for a yank) the bytes
    /// `range`; nothing is kept when it is empty. A kill right after
    /// another joins it, as readline's do: after it when it is past the
    /// caret, before it otherwise, so a yank brings back both.
    pub(crate) fn kill(&mut self, range: Range<usize>) -> Edit {
        if range.is_empty() {
            return Edit::Moved;
        }
        let killed = &self.text[range.clone()];
        let (last, caret) = (self.last, self.caret);
        with_kills(|kills| match (last, kills.front_mut()) {
            (Some(ChangeKind::Kill), Some(newest)) if range.start >= caret => {
                newest.push_str(killed);
            }
            (Some(ChangeKind::Kill), Some(newest)) => newest.insert_str(0, killed),
            _ => {
                kills.push_front(killed.to_owned());
                kills.truncate(MAX_KILLS);
            }
        });
        self.delete(range, ChangeKind::Kill)
    }

    /// Kills from the caret to the end of its line, or the line feed
    /// ending it when the caret is there already.
    pub(crate) fn kill_to_end(&mut self) -> Edit {
        let end = match self.line_end(self.caret) {
            end if end == self.caret => self.next_boundary(end),
            end => end,
        };
        self.kill(self.caret..end)
    }

    /// Kills from the start of the caret's line to the caret.
    pub(crate) fn kill_to_start(&mut self) -> Edit {
        self.kill(self.line_start(self.caret)..self.caret)
    }

    /// Kills the selection, or the word before the caret.
    pub(crate) fn kill_word_backward(&mut self) -> Edit {
        let range = self
            .selection()
            .unwrap_or(self.word_start_before(self.caret)..self.caret);
        self.kill(range)
    }

    /// Kills the word after the caret.
    pub(crate) fn kill_word_forward(&mut self) -> Edit {
        self.kill(self.caret..self.word_end_after(self.caret))
    }

    /// Inserts the newest kill at the caret, over the selection.
    pub(crate) fn yank(&mut self) -> Edit {
        let Some(killed) = with_kills(|kills| kills.front().cloned()) else {
            return Edit::Moved;
        };
        let start = self.selection().map_or(self.caret, |range| range.start);
        let edit = self.replace_selection(&killed, ChangeKind::Yank);
        self.yanked = start..start + killed.len();
        edit
    }

    /// Right after a yank or a yank pop, puts the next older kill in place
    /// of what it inserted, cycling through the kill ring, as readline's
    /// `M-y` does; nothing otherwise.
    pub(crate) fn yank_pop(&mut self) -> Edit {
        if self.last != Some(ChangeKind::Yank) || with_kills(|kills| kills.len()) < 2 {
            return Edit::Moved;
        }
        let Some(killed) = with_kills(|kills| {
            kills.rotate_left(1);
            kills.front().cloned()
        }) else {
            return Edit::Moved;
        };
        let range = self.yanked.clone();
        let edit = self.splice(range.clone(), &killed, ChangeKind::Yank);
        self.yanked = range.start..range.start + killed.len();
        edit
    }

    /// Swaps the character before the caret with the one after it and
    /// moves past both, or the two before the caret at a line's end, as
    /// readline's `C-t` does; nothing at a line's start or with fewer than
    /// two characters on the line.
    pub(crate) fn transpose_chars(&mut self) -> Edit {
        let line_start = self.line_start(self.caret);
        if self.caret == line_start {
            return Edit::Moved;
        }
        let end = match self.line_end(self.caret) {
            end if end == self.caret => end,
            _ => self.next_boundary(self.caret),
        };
        let middle = self.previous_boundary(end);
        let start = self.previous_boundary(middle);
        if start == middle || start < line_start {
            return Edit::Moved;
        }
        let swapped = [&self.text[middle..end], &self.text[start..middle]].concat();
        self.splice(start..end, &swapped, ChangeKind::Other)
    }

    /// Swaps the word before the caret with the word after it, from inside
    /// a word that word with the next, and moves past both, as Emacs's
    /// `M-t` does; before the first word, the first two, and after the
    /// last, the last two.
    pub(crate) fn transpose_words(&mut self) -> Edit {
        let inside = |at: usize| {
            let before = self.text[..at].chars().next_back();
            let after = self.text[at..].chars().next();
            before.zip(after).is_some_and(|(before, after)| {
                CharClass::of(before).is_word() && CharClass::of(after).is_word()
            })
        };
        let from = match inside(self.caret) {
            true => self.word_end_after(self.caret),
            false => self.caret,
        };
        let pair = match (self.word_before(from), self.word_after(from)) {
            (Some(first), Some(second)) => Some((first, second)),
            (None, Some(first)) => self.word_after(first.end).map(|second| (first, second)),
            (Some(second), None) => self.word_before(second.start).map(|first| (first, second)),
            (None, None) => None,
        };
        let Some((first, second)) = pair else {
            return Edit::Moved;
        };
        let swapped = [
            &self.text[second.clone()],
            &self.text[first.end..second.start],
            &self.text[first.clone()],
        ]
        .concat();
        self.splice(first.start..second.end, &swapped, ChangeKind::Other)
    }

    /// The word ending at or before `at`, if any.
    fn word_before(&self, at: usize) -> Option<Range<usize>> {
        let start = self.word_start_before(at);
        let end = self.word_end_after(start);
        let is_word = self.text[start..]
            .chars()
            .next()
            .is_some_and(|c| CharClass::of(c).is_word());
        (is_word && end <= at && start < end).then_some(start..end)
    }

    /// The word starting at or after `at`, if any.
    fn word_after(&self, at: usize) -> Option<Range<usize>> {
        let end = self.word_end_after(at);
        let start = self.word_start_before(end);
        (end > at && start >= at && start < end).then_some(start..end)
    }

    /// Changes the case of the text from the caret to the end of the next
    /// word as `case` says, and moves there, as Emacs's `M-u`, `M-l`, and
    /// `M-c` do.
    pub(crate) fn change_case(&mut self, case: Case) -> Edit {
        let end = self.word_end_after(self.caret);
        let range = self.caret..end;
        let before = &self.text[range.clone()];
        let changed = match case {
            Case::Capitalize => capitalized(before),
            Case::Lower => before.to_lowercase(),
            Case::Upper => before.to_uppercase(),
        };
        if changed == before {
            return self.move_to(end, false);
        }
        self.splice(range, &changed, ChangeKind::Other)
    }

    /// Moves to the first character of the caret's line that is not a
    /// blank, as Emacs's `M-m` does.
    pub(crate) fn move_to_indentation(&mut self, extend: bool) -> Edit {
        let start = self.line_start(self.caret);
        let blanks = self.text[start..self.line_end(self.caret)]
            .chars()
            .take_while(|c| is_blank(*c))
            .map(char::len_utf8)
            .sum::<usize>();
        self.move_to(start + blanks, extend)
    }

    /// Leaves one space where the caret is among blanks, the caret after
    /// it, as Emacs's `M-SPC` does: a run of blanks becomes one space, a
    /// lone space goes, and where there are none a space is typed.
    pub(crate) fn just_one_space(&mut self) -> Edit {
        let start = self.caret
            - self.text[..self.caret]
                .chars()
                .rev()
                .take_while(|c| is_blank(*c))
                .map(char::len_utf8)
                .sum::<usize>();
        let end = self.caret
            + self.text[self.caret..]
                .chars()
                .take_while(|c| is_blank(*c))
                .map(char::len_utf8)
                .sum::<usize>();
        let spaced = match &self.text[start..end] {
            " " => "",
            _ => " ",
        };
        self.splice(start..end, spaced, ChangeKind::Other)
    }

    /// Sets the mark at the caret and activates the region, as Emacs's
    /// `C-SPC` does: the motions grow the selection from here until an
    /// edit or [`LineEdit::drop_region`].
    pub(crate) fn set_mark(&mut self) -> Edit {
        self.move_to(self.caret, false);
        self.marking = true;
        Edit::Moved
    }

    /// Whether the region is active.
    pub(crate) fn is_marking(&self) -> bool {
        self.marking
    }

    /// Leaves the region and the count, as Emacs's `C-g` does: whether
    /// there was either to drop.
    pub(crate) fn drop_region(&mut self) -> bool {
        let dropped = self.marking || self.count.is_some() || self.prefix;
        self.marking = false;
        self.count = None;
        self.prefix = false;
        if self.anchor.is_some() {
            self.move_to(self.caret, false);
        }
        dropped
    }

    /// Swaps the caret and the mark, as Emacs's `C-x C-x` does.
    pub(crate) fn exchange_mark(&mut self) -> Edit {
        if let Some(anchor) = self.anchor {
            self.anchor = Some(self.caret);
            self.caret = anchor;
        }
        self.last = None;
        Edit::Moved
    }

    /// Keeps the selection on the kill ring, as Emacs's `M-w` does, leaving
    /// the region: the text copied, for the clipboard too.
    pub(crate) fn copy_region(&mut self) -> Option<String> {
        let copied = self.selected_text()?.to_owned();
        with_kills(|kills| {
            kills.push_front(copied.clone());
            kills.truncate(MAX_KILLS);
        });
        self.drop_region();
        Some(copied)
    }

    /// Whether `C-x` waits for the key after it.
    pub(crate) fn take_prefix(&mut self) -> bool {
        std::mem::take(&mut self.prefix)
    }

    /// Makes `C-x` wait for the key after it.
    pub(crate) fn start_prefix(&mut self) {
        self.prefix = true;
    }

    /// Adds `digit` to the count the next command runs with, as `M-1` and
    /// the rest do.
    pub(crate) fn add_count_digit(&mut self, digit: u32) {
        let count = self.count.unwrap_or(0) * DECIMAL + digit as usize;
        self.count = Some(count.min(MAX_COUNT));
    }

    /// How many times the next command runs, the count spent: one when none
    /// was given.
    pub(crate) fn take_count(&mut self) -> usize {
        self.count.take().unwrap_or(1).max(1)
    }

    /// Takes the text and caret back to before the last change.
    pub(crate) fn undo(&mut self) -> Edit {
        let Some(step) = self.undo.pop_back() else {
            return Edit::Moved;
        };
        let range = step.start..step.start + step.inserted.len();
        self.replace(range, &step.removed, None);
        self.caret = step.caret;
        self.redo.push(step);
        Edit::Changed
    }

    /// Makes again the last change undone.
    pub(crate) fn redo(&mut self) -> Edit {
        let Some(step) = self.redo.pop() else {
            return Edit::Moved;
        };
        let range = step.start..step.start + step.removed.len();
        self.replace(range, &step.inserted, None);
        self.undo.push_back(step);
        Edit::Changed
    }

    /// Puts `text` in place of the selection, or at the caret, as a change
    /// of `kind`.
    fn replace_selection(&mut self, text: &str, kind: ChangeKind) -> Edit {
        self.splice(
            self.selection().unwrap_or(self.caret..self.caret),
            text,
            kind,
        )
    }

    /// Deletes the bytes `range` as a change of `kind`, leaving the caret
    /// at its start.
    fn delete(&mut self, range: Range<usize>, kind: ChangeKind) -> Edit {
        match range.is_empty() {
            true => Edit::Moved,
            false => self.splice(range, "", kind),
        }
    }

    /// Puts `text` in place of the bytes `range` as a change of `kind`, the
    /// caret after it and nothing selected. Undo takes it back on its own,
    /// or with the characters typed right before it.
    fn splice(&mut self, range: Range<usize>, text: &str, kind: ChangeKind) -> Edit {
        if self.text[range.clone()] == *text {
            // Two of the same letter swapped, say: no step to undo.
            self.move_to(range.end, false);
            return Edit::Moved;
        }
        let merges = kind == ChangeKind::Typing && self.last == Some(kind) && range.is_empty();
        match self.undo.back_mut().filter(|_| merges) {
            Some(step) => step.inserted.push_str(text),
            None => {
                self.undo.push_back(Step {
                    caret: self.caret,
                    inserted: text.to_owned(),
                    removed: self.text[range.clone()].to_owned(),
                    start: range.start,
                });
                if self.undo.len() > MAX_UNDO {
                    self.undo.pop_front();
                }
            }
        }
        self.redo.clear();
        self.replace(range, text, Some(kind));
        Edit::Changed
    }

    /// Puts `text` in place of the bytes `range`, the caret after it and
    /// nothing selected, `last` the kind of change it was.
    fn replace(&mut self, range: Range<usize>, text: &str, last: Option<ChangeKind>) {
        let change = Changed {
            new_end: range.start + text.len(),
            old_end: range.end,
            start: range.start,
        };
        self.changed = Some(match self.changed {
            Some(before) => before.then(change),
            None => change,
        });
        self.text.replace_range(range.clone(), text);
        let end = range.start + text.len();
        self.caret = self.outside_ending(end);
        self.anchor = None;
        self.marking = false;
        // What is typed next goes elsewhere than after this.
        self.last = last.filter(|_| self.caret == end);
    }

    // --------------------------------------------------------------------
    // Boundaries
    // --------------------------------------------------------------------

    /// Where the line holding byte offset `offset` starts.
    pub(crate) fn line_start(&self, offset: usize) -> usize {
        self.text[..offset]
            .rfind(LINE_FEED)
            .map_or(0, |index| index + LINE_FEED.len())
    }

    /// Where the line holding byte offset `offset` ends, before its line
    /// feed and a carriage return before that.
    pub(crate) fn line_end(&self, offset: usize) -> usize {
        let Some(index) = self.text[offset..].find(LINE_FEED) else {
            return self.text.len();
        };
        let end = offset + index;
        let has_return = self.text[offset..=end].ends_with(CARRIAGE_RETURN_LINE_FEED);
        end - usize::from(has_return)
    }

    /// What ends the lines of the text: what ends its first.
    pub(crate) fn line_ending(&self) -> &'static str {
        let end = self.text.find(LINE_FEED);
        match end.is_some_and(|end| self.text[..=end].ends_with(CARRIAGE_RETURN_LINE_FEED)) {
            true => CARRIAGE_RETURN_LINE_FEED,
            false => LINE_FEED,
        }
    }

    /// `offset`, or the place before a carriage return and line feed it is
    /// between: the caret takes the two as one character.
    fn outside_ending(&self, offset: usize) -> usize {
        let (before, after) = self.text.split_at(offset);
        let is_between = before.ends_with('\r') && after.starts_with(LINE_FEED);
        offset - usize::from(is_between)
    }

    /// The char boundary before `offset`, or the start.
    fn previous_boundary(&self, offset: usize) -> usize {
        let before = &self.text[..offset];
        if before.ends_with(CARRIAGE_RETURN_LINE_FEED) {
            return offset - CARRIAGE_RETURN_LINE_FEED.len();
        }
        before
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    /// The char boundary after `offset`, or the end.
    fn next_boundary(&self, offset: usize) -> usize {
        let after = &self.text[offset..];
        if after.starts_with(CARRIAGE_RETURN_LINE_FEED) {
            return offset + CARRIAGE_RETURN_LINE_FEED.len();
        }
        after
            .chars()
            .next()
            .map_or(offset, |c| offset + c.len_utf8())
    }

    /// Where the word before `offset` starts, past any other characters
    /// between them; the start when there is no word.
    fn word_start_before(&self, offset: usize) -> usize {
        let mut chars = self.text[..offset].char_indices().rev().peekable();
        while chars
            .next_if(|&(_, c)| !CharClass::of(c).is_word())
            .is_some()
        {}
        let mut start = 0;
        while let Some((index, _)) = chars.next_if(|&(_, c)| CharClass::of(c).is_word()) {
            start = index;
        }
        start
    }

    /// Where the word after `offset` ends, past any other characters
    /// between them; the end when there is no word.
    fn word_end_after(&self, offset: usize) -> usize {
        let mut chars = self.text[offset..].char_indices().peekable();
        while chars
            .next_if(|&(_, c)| !CharClass::of(c).is_word())
            .is_some()
        {}
        while chars
            .next_if(|&(_, c)| CharClass::of(c).is_word())
            .is_some()
        {}
        chars
            .peek()
            .map_or(self.text.len(), |&(index, _)| offset + index)
    }
}

// ========================================================================
// Changed Implementations
// ========================================================================

impl Changed {
    /// Where `offset` of the text before, at or after what changed, is now.
    pub(crate) fn moved(&self, offset: usize) -> usize {
        offset - self.old_end + self.new_end
    }

    /// This change and `next`, made to the text it left, as one.
    fn then(self, next: Self) -> Self {
        let past = next.old_end.saturating_sub(self.new_end);
        let end = self.new_end.max(next.old_end);
        Self {
            new_end: end - next.old_end + next.new_end,
            old_end: self.old_end + past,
            start: self.start.min(next.start),
        }
    }
}

// ========================================================================
// CharClass Implementations
// ========================================================================

impl CharClass {
    /// The class of `c`.
    fn of(c: char) -> Self {
        if c == '\n' {
            Self::Break
        } else if c.is_alphanumeric() || c == '_' {
            Self::Word
        } else if c.is_whitespace() {
            Self::Space
        } else {
            Self::Other
        }
    }

    /// Whether this is the class words are made of.
    fn is_word(self) -> bool {
        self == Self::Word
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Runs `apply` on the thread's kill ring, which every field shares.
fn with_kills<R>(apply: impl FnOnce(&mut VecDeque<String>) -> R) -> R {
    KILLS.with(|kills| apply(&mut kills.borrow_mut()))
}

/// Whether `c` is part of a word, as the keys that go by word have it.
pub(crate) fn is_word(c: char) -> bool {
    CharClass::of(c).is_word()
}

/// Whether `c` is a blank: a space or a tab.
fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// `text` with its first letter or digit upper case and the rest lower.
fn capitalized(text: &str) -> String {
    let mut seen = false;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match (seen, c.is_alphanumeric()) {
            (false, true) => {
                seen = true;
                out.extend(c.to_uppercase());
            }
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// What `keeps` keeps of `text`.
fn clean(text: &str, keeps: Keeps) -> String {
    let is_kept = |c: char| match keeps {
        Keeps::All => true,
        Keeps::Line => !c.is_control(),
        Keeps::Lines => !c.is_control() || c == '\n',
    };
    text.chars().filter(|&c| is_kept(c)).collect()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_typing_inserts_at_the_caret_across_multibyte_characters() {
        let mut line = LineEdit::default();
        line.type_char('a');
        line.type_char('b');
        line.move_left(false);
        line.type_char('é');
        line.type_char('漢');
        assert_eq!(line.text(), "aé漢b");
        assert_eq!(
            line.cells_to(line.caret()),
            4,
            "the wide char takes two cells"
        );
        line.delete_backward();
        line.delete_backward();
        assert_eq!(line.text(), "ab");
    }

    #[test]
    fn test_inserted_text_lands_at_the_caret_without_control_characters() {
        let mut line = LineEdit::with_text("ab");
        line.move_left(false);
        assert_eq!(line.insert("你\n好"), Edit::Changed);
        assert_eq!(line.text(), "a你好b");
        assert_eq!(line.caret(), "a你好".len());
        assert_eq!(line.insert("\r"), Edit::Moved);
    }

    #[test]
    fn test_shift_motions_select_and_plain_motions_collapse_to_an_end() {
        let mut line = LineEdit::with_text("hello world");
        line.move_word_left(true);
        assert_eq!(line.selected_text(), Some("world"));
        line.move_left(true);
        assert_eq!(line.selected_text(), Some(" world"));
        line.move_right(false);
        assert_eq!(
            (line.selection(), line.caret()),
            (None, 11),
            "collapsed to the end"
        );
        line.move_word_left(true);
        line.move_left(false);
        assert_eq!(line.caret(), 6, "collapsed to the start");
        line.move_right(true);
        line.move_left(true);
        assert_eq!(line.selection(), None, "back at the anchor selects nothing");
    }

    #[test]
    fn test_typing_and_deleting_replace_the_selection() {
        let mut line = LineEdit::with_text("hello world");
        line.move_word_left(true);
        line.type_char('W');
        assert_eq!(line.text(), "hello W");
        line.select_all();
        assert_eq!(line.delete_backward(), Edit::Changed);
        assert_eq!(line.text(), "");
    }

    #[test]
    fn test_words_skip_punctuation_and_spaces_between_them() {
        let mut line = LineEdit::with_text("foo.bar  baz");
        line.move_word_left(false);
        assert_eq!(line.caret(), 9);
        line.move_word_left(false);
        assert_eq!(line.caret(), 4);
        line.move_word_left(false);
        assert_eq!(line.caret(), 0);
        line.move_word_right(false);
        assert_eq!(line.caret(), 3);
        line.move_word_right(false);
        assert_eq!(line.caret(), 7);
    }

    #[test]
    fn test_a_double_click_selects_the_run_of_one_kind_under_it() {
        let mut line = LineEdit::with_text("let x_1 = 42;");
        line.select_word_at(5);
        assert_eq!(line.selected_text(), Some("x_1"));
        line.select_word_at(7);
        assert_eq!(line.selected_text(), Some(" "));
        line.select_word_at(13);
        assert_eq!(line.selected_text(), Some(";"), "at the end, the last char");
    }

    #[test]
    fn test_kills_keep_their_text_for_a_yank() {
        let mut line = LineEdit::with_text("new tab now");
        line.kill_word_backward();
        assert_eq!(line.text(), "new tab ");
        line.move_to(0, false);
        line.kill_word_forward();
        assert_eq!(line.text(), " tab ");
        line.move_to(line.text().len(), false);
        line.yank();
        assert_eq!(line.text(), " tab new");
        line.move_to(4, false);
        line.kill_to_start();
        line.kill_to_end();
        assert_eq!(line.text(), "");
        line.yank();
        assert_eq!(line.text(), " tab new", "kills in a row join into one");
    }

    #[test]
    fn test_kills_in_a_row_join_in_text_order_and_a_motion_breaks_the_run() {
        let mut line = LineEdit::with_text("one two three");
        line.kill_word_backward();
        line.kill_word_backward();
        assert_eq!(line.text(), "one ");
        line.yank();
        assert_eq!(line.text(), "one two three", "a backward kill goes first");
        line.move_to(0, false);
        line.kill_word_forward();
        line.move_to(0, false);
        line.kill_word_forward();
        line.yank();
        assert_eq!(line.text(), " two three", "after a motion, a new kill");
    }

    #[test]
    fn test_a_yank_pop_cycles_older_kills_only_right_after_a_yank() {
        let mut line = LineEdit::with_text("alpha beta gamma");
        line.kill_word_backward();
        line.move_to(0, false);
        line.kill_word_forward();
        assert_eq!(line.text(), " beta ");
        assert_eq!(line.yank_pop(), Edit::Moved, "no yank to replace");
        line.yank();
        assert_eq!(line.text(), "alpha beta ");
        assert_eq!(line.yank_pop(), Edit::Changed);
        assert_eq!(line.text(), "gamma beta ", "the older kill");
        line.yank_pop();
        assert_eq!(line.text(), "alpha beta ", "around the ring");
        line.undo();
        assert_eq!(line.text(), "gamma beta ", "each pop undoes alone");
        line.type_char('!');
        assert_eq!(line.yank_pop(), Edit::Moved, "typing ends the yank");
    }

    #[test]
    fn test_transpose_swaps_around_the_caret_and_the_last_two_at_a_line_end() {
        let mut line = LineEdit::with_text("abcé");
        line.move_to(1, false);
        assert_eq!(line.transpose_chars(), Edit::Changed);
        assert_eq!((line.text(), line.caret()), ("bacé", 2));
        line.move_to(line.text().len(), false);
        line.transpose_chars();
        assert_eq!(line.text(), "baéc", "the two before the end");
        line.move_to(0, false);
        assert_eq!(line.transpose_chars(), Edit::Moved, "nothing at the start");
        let mut lines = LineEdit::multiline("ab\nc");
        lines.move_to(4, false);
        assert_eq!(lines.transpose_chars(), Edit::Moved, "never across a line");
        assert_eq!(LineEdit::with_text("a").transpose_chars(), Edit::Moved);
    }

    #[test]
    fn test_word_transposition_takes_the_words_around_the_caret_or_the_nearest_two() {
        let cases = [
            ("one two three", 1, "two one three", 7),
            ("one two three", 4, "two one three", 7),
            ("one two three", 13, "one three two", 13),
            ("one, two", 3, "two, one", 8),
        ];
        for (text, caret, swapped, after) in cases {
            let mut line = LineEdit::with_text(text);
            line.move_to(caret, false);
            assert_eq!(line.transpose_words(), Edit::Changed, "{text} at {caret}");
            assert_eq!(
                (line.text(), line.caret()),
                (swapped, after),
                "{text} at {caret}"
            );
        }
        assert_eq!(LineEdit::with_text("one").transpose_words(), Edit::Moved);
    }

    #[test]
    fn test_case_changes_run_to_the_end_of_the_next_word() {
        let mut line = LineEdit::with_text("hELLO wORLD");
        line.move_to(0, false);
        line.change_case(Case::Capitalize);
        assert_eq!((line.text(), line.caret()), ("Hello wORLD", 5));
        line.change_case(Case::Upper);
        assert_eq!(line.text(), "Hello WORLD", "from the caret, past the space");
    }

    #[test]
    fn test_typed_characters_undo_together_and_redo_comes_back() {
        let mut line = LineEdit::default();
        for c in "abc".chars() {
            line.type_char(c);
        }
        line.delete_backward();
        line.undo();
        assert_eq!(line.text(), "abc");
        line.undo();
        assert_eq!(line.text(), "", "the typed run is one step");
        assert_eq!(line.undo(), Edit::Moved);
        line.redo();
        assert_eq!((line.text(), line.caret()), ("abc", 3));
        line.type_char('d');
        assert_eq!(line.redo(), Edit::Moved, "a new change forgets redo");
    }

    #[test]
    fn test_undo_and_redo_go_back_and_forth_over_changes_of_every_kind() {
        let mut line = LineEdit::with_text("héllo wörld");
        let mut texts = vec![line.text().to_owned()];
        line.move_to(3, false);
        line.move_to(6, true);
        line.type_char('ü');
        line.type_char('x');
        texts.push(line.text().to_owned());
        line.transpose_words();
        texts.push(line.text().to_owned());
        line.kill_word_backward();
        texts.push(line.text().to_owned());
        line.yank();
        texts.push(line.text().to_owned());
        for text in texts.iter().rev().skip(1) {
            line.undo();
            assert_eq!(line.text(), text);
        }
        assert_eq!(line.caret(), 6, "where the first change found it");
        assert_eq!(line.undo(), Edit::Moved);
        for text in &texts[1..] {
            line.redo();
            assert_eq!(line.text(), text);
        }
        assert_eq!(line.redo(), Edit::Moved);
        line.undo();
        line.type_char('!');
        assert_eq!(line.redo(), Edit::Moved, "a new change drops the undone");
    }

    #[test]
    fn test_changes_in_a_row_are_told_as_the_one_part_they_touched() {
        let mut line = LineEdit::verbatim("0123456789".to_owned());
        assert_eq!(line.take_changed(), None);
        for (range, text) in [(4..6, "abc"), (2..3, ""), (8..9, "xyz"), (5..5, "-")] {
            line.put(range, text);
        }
        let changed = line.take_changed().expect("changed");
        let before = "0123456789";
        let now = line.text();
        assert_eq!(
            (&before[..changed.start], &before[changed.old_end..]),
            (&now[..changed.start], &now[changed.new_end..]),
            "the same on both sides of {changed:?}"
        );
        assert_eq!((changed.start, changed.old_end), (2, 9));
        assert_eq!(line.take_changed(), None);
    }

    #[test]
    fn test_the_caret_steps_over_a_windows_line_ending_at_once() {
        let mut line = LineEdit::verbatim("ab\r\ncd".to_owned());
        assert_eq!(line.line_end(1), 2, "before the carriage return");
        line.move_to(2, false);
        line.move_right(false);
        assert_eq!(line.caret(), 4);
        line.delete_backward();
        assert_eq!(line.text(), "abcd");
    }

    #[test]
    fn test_what_leaves_the_text_as_it_was_is_no_step_to_undo() {
        let mut line = LineEdit::verbatim("aa".to_owned());
        line.move_to(1, false);
        line.type_char('b');
        line.put(0..3, "aba");
        assert_eq!(line.caret(), 3);
        line.undo();
        assert_eq!(line.text(), "aa");
    }

    #[test]
    fn test_the_caret_never_stays_inside_a_windows_line_ending() {
        let mut line = LineEdit::verbatim("ax\n".to_owned());
        line.move_to(1, false);
        line.insert("\r");
        assert_eq!(line.caret(), 2, "not before a line feed yet");
        line.delete_forward();
        assert_eq!((line.text(), line.caret()), ("a\r\n", 1));
        line.type_char('b');
        assert_eq!(line.text(), "ab\r\n");
        line.undo();
        line.undo();
        assert_eq!(line.text(), "a\rx\n");
    }

    #[test]
    fn test_a_cell_position_rounds_to_the_nearest_boundary() {
        let line = LineEdit::with_text("a漢b");
        assert_eq!(line.offset_at_cells(0.4), 0);
        assert_eq!(line.offset_at_cells(0.6), 1);
        assert_eq!(
            line.offset_at_cells(1.9),
            1,
            "the left half of the wide char"
        );
        assert_eq!(line.offset_at_cells(2.1), 4);
        assert_eq!(line.offset_at_cells(9.0), 5);
        assert_eq!(line.offset_at_cells(-3.0), 0);
    }

    #[test]
    fn test_edits_with_nothing_to_delete_change_nothing() {
        let mut line = LineEdit::default();
        assert_eq!(line.delete_backward(), Edit::Moved);
        assert_eq!(line.kill_to_end(), Edit::Moved);
        assert_eq!(line.type_char('\n'), Edit::Moved);
    }

    #[test]
    fn test_multiline_text_keeps_line_feeds_and_kills_by_line() {
        let mut lines = LineEdit::multiline("one\r\ntwo\tthree");
        assert_eq!(lines.text(), "one\ntwothree", "only line feeds stay");
        lines.move_to(5, false);
        lines.kill_to_end();
        assert_eq!(lines.text(), "one\nt", "to the line's end");
        lines.move_to(3, false);
        lines.kill_to_end();
        assert_eq!(lines.text(), "onet", "at the end, the line feed");
        lines.insert("\nx\n");
        lines.kill_to_start();
        assert_eq!(lines.text(), "one\nx\nt", "nothing before the caret");
        lines.move_to(5, false);
        lines.kill_to_start();
        assert_eq!(lines.text(), "one\n\nt");
    }

    #[test]
    fn test_a_new_line_is_its_own_undo_step_and_one_line_takes_none() {
        let mut lines = LineEdit::multiline("");
        lines.type_char('a');
        lines.insert_newline();
        lines.type_char('b');
        lines.undo();
        assert_eq!(lines.text(), "a\n");
        lines.undo();
        assert_eq!(lines.text(), "a");
        let mut line = LineEdit::with_text("a");
        assert_eq!(line.insert_newline(), Edit::Moved);
        line.set_text("x\ny");
        assert_eq!(line.text(), "xy");
    }

    #[test]
    fn test_a_double_click_on_a_line_end_never_selects_into_the_next_line() {
        let mut lines = LineEdit::multiline("ab  \n  cd");
        lines.select_word_at(3);
        assert_eq!(lines.selected_text(), Some("  "));
    }
}
