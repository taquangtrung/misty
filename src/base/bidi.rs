//! Rows of text holding right-to-left letters (Hebrew, Arabic), whose
//! characters show in another order than they are written in: where each is
//! on the cell grid, and which offset an arrow key goes to.

use std::iter;
use std::ops::Range;

use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

use super::text;

// ========================================================================
// Data Structures
// ========================================================================

/// The characters of one row of text, left to right as they show.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct VisualRow {
    /// Whether the line it is of reads right to left as a whole.
    is_rtl: bool,
    pieces: Vec<Piece>,
    /// The bytes of the line it holds.
    range: Range<usize>,
}

/// A character with the marks on it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Piece {
    /// Where it ends in the line's bytes.
    end: usize,
    /// Whether it reads right to left.
    is_rtl: bool,
    /// Its first cell in the row.
    left: usize,
    /// The cell after its last.
    right: usize,
    /// Where it starts in the line's bytes.
    start: usize,
}

// ========================================================================
// VisualRow Implementations
// ========================================================================

impl VisualRow {
    /// The bytes `range` of `line`, which holds no line feed.
    pub(crate) fn new(line: &str, range: Range<usize>) -> Self {
        let info = BidiInfo::new(line, None);
        let Some(paragraph) = info.paragraphs.first() else {
            return Self::default();
        };
        let levels = info.reordered_levels(paragraph, range.clone());
        let mut pieces: Vec<Piece> = Vec::new();
        for (index, c) in line[range.clone()].char_indices() {
            let start = range.start + index;
            let end = start + c.len_utf8();
            // A tab is wider as drawn, but takes its own place in the order.
            let width = match c {
                '\t' => 1,
                c => text::char_width(c),
            };
            match (width, pieces.last_mut()) {
                (0, Some(last)) => last.end = end,
                (0, None) => {}
                (width, _) => pieces.push(Piece {
                    end,
                    is_rtl: levels[start].is_rtl(),
                    left: 0,
                    right: width,
                    start,
                }),
            }
        }
        let piece_levels: Vec<Level> = pieces.iter().map(|piece| levels[piece.start]).collect();
        let mut col = 0;
        let pieces = visual_indices(&piece_levels)
            .into_iter()
            .map(|index| {
                let piece = pieces[index];
                let left = col;
                col += piece.right;
                Piece {
                    left,
                    right: col,
                    ..piece
                }
            })
            .collect();
        Self {
            is_rtl: paragraph.level.is_rtl(),
            pieces,
            range,
        }
    }

    /// Whether its line reads right to left as a whole.
    pub(crate) fn is_rtl(&self) -> bool {
        self.is_rtl
    }

    /// The cells left of the caret before byte offset `offset`: at the side
    /// the character there starts on, or past the one that ends there.
    pub(crate) fn cells_to(&self, offset: usize) -> usize {
        let starting = self.pieces.iter().find(|piece| piece.start == offset);
        let around = || {
            let mut pieces = self.pieces.iter();
            pieces.find(|piece| piece.start < offset && offset < piece.end)
        };
        let ending = || self.pieces.iter().find(|piece| piece.end == offset);
        match (starting.or_else(around), ending()) {
            (Some(piece), _) if piece.is_rtl => piece.right,
            (Some(piece), _) => piece.left,
            (None, Some(piece)) if piece.is_rtl => piece.left,
            (None, Some(piece)) => piece.right,
            (None, None) => 0,
        }
    }

    /// The offset nearest `cells` cells from its left.
    pub(crate) fn offset_at_cells(&self, cells: f32) -> usize {
        let Some(piece) = self
            .pieces
            .iter()
            .find(|piece| cells < piece.right as f32)
            .or_else(|| self.pieces.last())
        else {
            return self.range.start;
        };
        let is_left_half = cells < (piece.left + piece.right) as f32 / 2.0;
        match is_left_half != piece.is_rtl {
            true => piece.start,
            false => piece.end,
        }
    }

    /// The cells the characters in the bytes `range` cover, piece by piece
    /// from the left.
    pub(crate) fn spans(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        let mut spans: Vec<Range<usize>> = Vec::new();
        let covered = |piece: &&Piece| piece.start < range.end && piece.end > range.start;
        for piece in self.pieces.iter().filter(covered) {
            match spans.last_mut() {
                Some(last) if last.end == piece.left => last.end = piece.right,
                _ => spans.push(piece.left..piece.right),
            }
        }
        spans
    }

    /// The offset up to `last` whose caret is the next one to the right of
    /// that of `offset`, or to the left; `None` past the row's edge.
    pub(crate) fn step(&self, offset: usize, last: usize, to_right: bool) -> Option<usize> {
        let from = self.cells_to(offset);
        let edges = self
            .pieces
            .iter()
            .flat_map(|piece| [piece.start, piece.end]);
        edges
            .filter(|edge| *edge <= last)
            .map(|edge| (self.cells_to(edge), edge))
            .filter(|(cells, _)| match to_right {
                true => *cells > from,
                false => *cells < from,
            })
            // Two offsets can share a place, where the direction changes.
            .min_by_key(|(cells, edge)| (cells.abs_diff(from), edge.abs_diff(offset)))
            .map(|(_, edge)| edge)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Whether `text` holds right-to-left letters, or marks that turn it.
pub(crate) fn has_rtl(text: &str) -> bool {
    !text.is_ascii()
        && text.chars().any(|c| {
            matches!(
                bidi_class(c),
                BidiClass::AL
                    | BidiClass::AN
                    | BidiClass::R
                    | BidiClass::RLE
                    | BidiClass::RLI
                    | BidiClass::RLO
            )
        })
}

/// The cells left of the caret before byte offset `offset` of `row`, a row
/// on its own.
pub(crate) fn cells_to(row: &str, offset: usize) -> usize {
    match has_rtl(row) {
        true => VisualRow::new(row, 0..row.len()).cells_to(offset),
        false => text::width(&row[..offset]),
    }
}

/// The char boundary of `row`, a row on its own, nearest `cells` cells from
/// its left: before a character when they fall in the half it starts on,
/// after it otherwise.
pub(crate) fn offset_at_cells(row: &str, cells: f32) -> usize {
    if has_rtl(row) {
        return VisualRow::new(row, 0..row.len()).offset_at_cells(cells);
    }
    let mut start = 0.0;
    for (index, c) in row.char_indices() {
        let width = text::char_width(c) as f32;
        if cells < start + width / 2.0 {
            return index;
        }
        start += width;
    }
    row.len()
}

/// The cells the bytes `range` of `row`, a row on its own, cover, piece by
/// piece from the left.
pub(crate) fn spans(row: &str, range: &Range<usize>) -> Vec<Range<usize>> {
    match has_rtl(row) {
        true => VisualRow::new(row, 0..row.len()).spans(range),
        false => iter::once(cells_to(row, range.start)..cells_to(row, range.end)).collect(),
    }
}

/// The indices of items at `levels` in visual order, left to right: from
/// the highest level down to the lowest odd one, every stretch at that
/// level or above is reversed (rule L2 of the bidirectional algorithm).
pub(crate) fn visual_indices(levels: &[Level]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let numbers = || levels.iter().map(Level::number);
    let highest = numbers().max().unwrap_or(0);
    let lowest_odd = numbers().min().map_or(1, |lowest| lowest | 1);
    for level in (lowest_odd..=highest).rev() {
        let mut index = 0;
        while index < order.len() {
            if levels[order[index]].number() < level {
                index += 1;
                continue;
            }
            let start = index;
            while index < order.len() && levels[order[index]].number() >= level {
                index += 1;
            }
            order[start..index].reverse();
        }
    }
    order
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// Shalom, four letters of two bytes each.
    const WORD: &str = "שלום";

    fn row(line: &str) -> VisualRow {
        VisualRow::new(line, 0..line.len())
    }

    /// The offsets arrow presses go through from `start`.
    fn walk(line: &str, start: usize, to_right: bool) -> Vec<usize> {
        let row = row(line);
        let next = |at: &usize| row.step(*at, line.len(), to_right);
        iter::successors(Some(start), next).collect()
    }

    #[test]
    fn test_right_goes_back_through_a_right_to_left_word() {
        assert_eq!(walk(WORD, 0, false), [0, 2, 4, 6, 8]);
        assert_eq!(walk(WORD, 8, true), [8, 6, 4, 2, 0]);
        assert!(row(WORD).is_rtl());
    }

    #[test]
    fn test_every_press_moves_the_caret_the_way_of_the_arrow_in_mixed_text() {
        let line = format!("ab {WORD} 12 {WORD} cd");
        let row = row(&line);
        for (start, to_right) in [(0, true), (line.len(), false)] {
            let places: Vec<usize> = walk(&line, start, to_right)
                .into_iter()
                .map(|offset| row.cells_to(offset))
                .collect();
            let is_on = |pair: &[usize]| (pair[0] < pair[1]) == to_right && pair[0] != pair[1];
            assert!(places.windows(2).all(is_on), "{places:?}");
            // Of the 19 sides of 18 cells, an offset beside a change of
            // direction shows on one side of it only.
            assert_eq!(places.len(), 17);
        }
    }

    #[test]
    fn test_a_place_and_its_offset_agree() {
        let line = format!("a{WORD}");
        let row = row(&line);
        // The word's first letter is the rightmost.
        assert_eq!(row.cells_to(1), 5);
        assert_eq!(row.offset_at_cells(4.9), 1);
        assert_eq!(row.offset_at_cells(1.1), line.len());
        assert_eq!(row.cells_to(line.len()), 1);
    }

    #[test]
    fn test_a_selection_across_a_change_of_direction_is_in_two_pieces() {
        let line = format!("ab{WORD}");
        // The b and the first letter, which is at the far right.
        assert_eq!(row(&line).spans(&(1..4)), [1..2, 5..6]);
        let all = row(&line).spans(&(0..line.len()));
        assert_eq!((all.len(), all[0].clone()), (1, 0..6));
    }

    #[test]
    fn test_a_wrapped_row_takes_the_direction_of_its_line() {
        let line = format!("{WORD} abc");
        let row = VisualRow::new(&line, 9..line.len());
        assert!(row.is_rtl());
        assert_eq!(row.cells_to(9), 0, "its letters still read left to right");
    }

    #[test]
    fn test_marks_stay_with_their_letter() {
        // Shin with a dot and a vowel: three characters, one cell.
        let line = "\u{5e9}\u{5c1}\u{5b8}\u{5dc}";
        assert_eq!(walk(line, 0, false), [0, 6, 8]);
    }

    #[test]
    fn test_only_text_with_such_letters_needs_it() {
        assert!(!has_rtl("plain ascii"));
        assert!(!has_rtl("漢字 é 🙂"));
        assert!(has_rtl("a مرحبا"));
    }
}
