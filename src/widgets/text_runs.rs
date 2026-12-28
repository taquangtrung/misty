//! Text as screen readers read it: a text run for each line shown, with
//! its characters, words, and where they are, so that a reader can go
//! through it by line, word, and character, follow the caret, and say
//! where to put it. A line longer than a run holds goes on in the next.

use std::ops::Range;

use accesskit::{Node, Role, TextDirection, TextPosition, TextSelection};

use super::super::app::access::{AccessPosition, AccessSelection, node_id};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::base::geometry::Rect;
use super::text_field::line::is_word;

// ========================================================================
// Constants
// ========================================================================

/// The most characters in one run: where its words start is counted in
/// bytes.
const RUN_CHARACTERS: usize = u8::MAX as usize;

/// The most bytes of a line whose characters are placed. One this long
/// runs far out of the window, and placing it costs its length squared.
const PLACED_BYTES: usize = 1000;

/// How far the number of a line is shifted in that of a run, past those of
/// the runs of one line.
const LINE_SHIFT: u32 = 32;

/// What ends a line, one character to a reader.
const LINE_ENDINGS: [&str; 2] = ["\r\n", "\n"];

// ========================================================================
// Data Structures
// ========================================================================

/// The text of a widget in the lines it shows.
#[derive(Debug)]
pub(crate) struct TextRuns<'a> {
    /// What the widget is described as; the runs are its children.
    id: FocusId,
    /// The lines described, top to bottom; at least one.
    lines: Vec<TextLine>,
    /// The text they are of.
    text: &'a str,
}

/// One line shown.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TextLine {
    /// Its number in the whole text.
    pub(crate) index: usize,
    /// The bytes it shows, a line ending included, so that the lines follow
    /// one another without a gap.
    pub(crate) range: Range<usize>,
}

/// One run of a line.
#[derive(Clone, Debug)]
struct Run {
    id: FocusId,
    range: Range<usize>,
}

// ========================================================================
// TextRuns Implementations
// ========================================================================

impl<'a> TextRuns<'a> {
    /// `lines` of `text`, in the widget described as `id`.
    pub(crate) fn new(id: FocusId, text: &'a str, lines: Vec<TextLine>) -> Self {
        Self { id, lines, text }
    }

    /// The lines described.
    pub(crate) fn lines(&self) -> &[TextLine] {
        &self.lines
    }

    /// Describes the runs, in the node open now, each line where `place`
    /// says it is. `extent` says where a character starts and ends across
    /// the window, the end left of the start when it reads right to left;
    /// `None` for one that was not drawn.
    pub(crate) fn describe(
        &self,
        frame: &mut Frame,
        place: impl Fn(&TextLine) -> Rect,
        extent: impl Fn(&TextLine, Range<usize>) -> Option<(f32, f32)>,
    ) {
        for line in &self.lines {
            let rect = place(line);
            let runs = self.runs_of(line);
            for (index, run) in runs.iter().enumerate() {
                let text = &self.text[run.range.clone()];
                let mut node = Node::new(Role::TextRun);
                node.set_value(text);
                node.set_character_lengths(
                    characters(text)
                        .map(|character| character.len() as u8)
                        .collect::<Vec<_>>(),
                );
                node.set_word_starts(word_starts(text, &self.text[..run.range.start]));
                if line.range.len() <= PLACED_BYTES {
                    set_places(&mut node, text, rect, frame.is_mirrored(), |range| {
                        let start = run.range.start;
                        extent(line, start + range.start..start + range.end)
                    });
                }
                if let Some(before) = index.checked_sub(1) {
                    node.set_previous_on_line(node_id(runs[before].id));
                }
                if let Some(after) = runs.get(index + 1) {
                    node.set_next_on_line(node_id(after.id));
                }
                frame.access(run.id, rect, node);
            }
        }
    }

    /// The selection from `anchor` to `focus`, byte offsets of the text,
    /// each held to the lines described.
    pub(crate) fn selection(&self, anchor: usize, focus: usize) -> TextSelection {
        TextSelection {
            anchor: self.position(anchor),
            focus: self.position(focus),
        }
    }

    /// Where a reader finds byte offset `offset` of the text, held to the
    /// lines described.
    pub(crate) fn position(&self, offset: usize) -> TextPosition {
        let (Some(first), Some(last)) = (self.lines.first(), self.lines.last()) else {
            return TextPosition {
                character_index: 0,
                node: node_id(self.id),
            };
        };
        let offset = offset.clamp(first.range.start, last.range.end);
        let after = self
            .lines
            .partition_point(|line| line.range.start <= offset);
        let runs = self.runs_of(&self.lines[after.saturating_sub(1)]);
        let run = runs
            .iter()
            .rev()
            .find(|run| run.range.start <= offset)
            .unwrap_or(&runs[0]);
        TextPosition {
            character_index: characters(&self.text[run.range.start..offset]).count(),
            node: node_id(run.id),
        }
    }

    /// The byte offsets from which and to which `selection` asks to select,
    /// or `None` when it is not of these runs.
    pub(crate) fn offsets(&self, selection: AccessSelection) -> Option<(usize, usize)> {
        if selection.id != self.id {
            return None;
        }
        Some((
            self.offset(selection.anchor)?,
            self.offset(selection.focus)?,
        ))
    }

    /// The byte offset of the text at `position`.
    pub(crate) fn offset(&self, position: AccessPosition) -> Option<usize> {
        let run = self
            .lines
            .iter()
            .flat_map(|line| self.runs_of(line))
            .find(|run| run.id == position.run)?;
        let before = characters(&self.text[run.range.clone()]).take(position.character);
        Some(run.range.start + before.map(str::len).sum::<usize>())
    }

    /// The runs of `line`: at least one, more for a long one.
    fn runs_of(&self, line: &TextLine) -> Vec<Run> {
        let text = &self.text[line.range.clone()];
        let mut starts = vec![0];
        let mut at = 0;
        for (index, character) in characters(text).enumerate() {
            if index > 0 && index % RUN_CHARACTERS == 0 {
                starts.push(at);
            }
            at += character.len();
        }
        let ends = starts[1..].iter().copied().chain([text.len()]);
        starts
            .iter()
            .zip(ends)
            .enumerate()
            .map(|(piece, (&start, end))| Run {
                id: self
                    .id
                    .child((line.index as u64) << LINE_SHIFT | piece as u64),
                range: line.range.start + start..line.range.start + end,
            })
            .collect()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The characters the caret steps over in `text`: each one of its own, but
/// a line ending as one.
fn characters(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let ending = LINE_ENDINGS
            .iter()
            .find(|ending| rest.starts_with(**ending));
        let length = match ending {
            Some(ending) => ending.len(),
            None => rest.chars().next()?.len_utf8(),
        };
        let (character, after) = rest.split_at(length);
        rest = after;
        Some(character)
    })
}

/// Which characters of `text`, which comes after `before`, start a word, as
/// the keys that go by word have it.
fn word_starts(text: &str, before: &str) -> Vec<u8> {
    let mut was_word = before.chars().next_back().is_some_and(is_word);
    let mut starts = Vec::new();
    for (index, character) in characters(text).enumerate() {
        let now = character.chars().all(is_word);
        if now && !was_word {
            starts.push(index as u8);
        }
        was_word = now;
    }
    starts
}

/// Sets where the characters of `text` are in `rect` on `node`, when
/// `extent` knows it of each; both are the other way around than they will
/// be seen in a frame that is `mirrored`.
fn set_places(
    node: &mut Node,
    text: &str,
    rect: Rect,
    mirrored: bool,
    extent: impl Fn(Range<usize>) -> Option<(f32, f32)>,
) {
    let mut at = 0;
    let extents: Option<Vec<(f32, f32)>> = characters(text)
        .map(|character| {
            let start = at;
            at += character.len();
            extent(start..at)
        })
        .collect();
    let Some(extents) = extents else {
        return;
    };
    // The way of its first character that is wide enough to tell.
    let goes_left = extents
        .iter()
        .find(|(start, end)| start != end)
        .is_some_and(|(start, end)| end < start);
    node.set_text_direction(match goes_left != mirrored {
        true => TextDirection::RightToLeft,
        false => TextDirection::LeftToRight,
    });
    let positions: Vec<f32> = extents
        .iter()
        .map(|(start, end)| match goes_left {
            true => rect.x + rect.width - start.max(*end),
            false => start.min(*end) - rect.x,
        })
        .collect();
    let widths: Vec<f32> = extents
        .iter()
        .map(|(start, end)| (end - start).abs())
        .collect();
    node.set_character_positions(positions);
    node.set_character_widths(widths);
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use accesskit::{Action, ActionData, ActionRequest, TreeId};
    use accesskit_consumer::{NodeRef, TextPosition as Place, Tree};

    use super::*;
    use crate::app::access::{access_action, find_node};
    use crate::app::widget::Response;
    use crate::base::theme::Theme;
    use crate::testing::{TestWindow, access_tree};
    use crate::widgets::{CodeView, TextArea, TextField};
    use crate::{AccessAction, Widget};

    const ID: FocusId = FocusId::new("text");

    fn line(index: usize, range: Range<usize>) -> TextLine {
        TextLine { index, range }
    }

    /// Where a reader would say `position` is.
    fn asked(position: TextPosition) -> AccessPosition {
        AccessPosition {
            character: position.character_index,
            run: FocusId::from_raw(position.node.0),
        }
    }

    #[test]
    fn test_every_boundary_goes_to_a_reader_and_back() {
        let long = "é".repeat(RUN_CHARACTERS * 2 + 3);
        let text = format!("one\r\ntwo\n{long}\n");
        let (second, third) = (5, 9);
        let end = text.len();
        let lines = vec![
            line(0, 0..second),
            line(1, second..third),
            line(2, third..end),
            line(3, end..end),
        ];
        let runs = TextRuns::new(ID, &text, lines);
        for (offset, _) in text.char_indices().chain([(end, ' ')]) {
            // Between the two characters of a line ending is no place.
            if offset == second - 1 {
                continue;
            }
            assert_eq!(
                runs.offset(asked(runs.position(offset))),
                Some(offset),
                "{offset}"
            );
        }
        let elsewhere = AccessPosition {
            character: 0,
            run: FocusId::new("another"),
        };
        assert_eq!(runs.offset(elsewhere), None);
    }

    /// `draw`n in a narrow window, as a platform's adapter reads it.
    fn read(draw: impl FnOnce(&mut Frame, Rect)) -> (Tree, Frame) {
        let window = TestWindow::new(200, 200);
        let mut frame = window.frame();
        draw(&mut frame, Rect::new(0.0, 0.0, 200.0, 200.0));
        let update = access_tree(&frame, "t");
        assert!(find_node(&update, ID).is_some(), "described");
        (Tree::new(update, true), frame)
    }

    fn widget_in(tree: &Tree) -> NodeRef<'_> {
        let root = tree.state().root();
        root.children().next().expect("the widget")
    }

    /// What `frame` asks of the app when a reader selects from `anchor` to
    /// `focus`.
    fn select(frame: &Frame, anchor: Place<'_>, focus: Place<'_>) -> AccessAction {
        let request = ActionRequest {
            action: Action::SetTextSelection,
            data: Some(ActionData::SetTextSelection(TextSelection {
                anchor: anchor.to_raw(),
                focus: focus.to_raw(),
            })),
            target_node: node_id(ID),
            target_tree: TreeId::ROOT,
        };
        access_action(&request, &frame.access).expect("an action")
    }

    #[test]
    fn test_a_reader_goes_through_an_area_by_line_and_word_and_selects() {
        for monospace in [false, true] {
            let mut area = TextArea::with_text("some words that wrap at the edge of it\nlast");
            if monospace {
                area = area.with_monospace_font();
            }
            let theme = Theme::dark();
            let (tree, frame) = read(|frame, rect| {
                area.draw(frame, rect, &theme);
                area.access(frame, ID);
            });
            let node = widget_in(&tree);
            let whole = node.document_range();
            assert_eq!(whole.text(), area.text(), "nothing lost at a line's end");
            let start = whole.start();
            let second = start.forward_to_line_start();
            assert!(!second.is_paragraph_start(), "the first line wraps");
            let last = start.forward_to_paragraph_start();
            assert!(last.is_line_start() && !last.is_document_end());
            let word = start.forward_to_word_start();
            let mut line = word.to_degenerate_range();
            line.set_end(word.forward_to_word_end());
            assert_eq!(line.text(), "words ");
            let shown = line.bounding_boxes();
            assert!(shown[0].x0 > 0.0 && shown[0].width() > 10.0, "{shown:?}");
            let action = select(&frame, last, word);
            assert!(!Response::is_ignored(&area.access_action(ID, action)));
            assert_eq!(area.selection(), Some(5..39));
        }
    }

    #[test]
    fn test_a_reader_selects_and_replaces_the_text_of_a_field_and_a_masked_one() {
        for masked in [false, true] {
            let mut field = TextField::with_text("aéb cd");
            field.set_masked(masked);
            let theme = Theme::dark();
            let (tree, frame) = read(|frame, rect| {
                field.draw(frame, rect, &theme);
                field.access(frame, ID);
            });
            let node = widget_in(&tree);
            let start = node.document_range().start();
            let second = start.forward_to_character_start();
            let action = select(&frame, second, second.forward_to_character_start());
            field.access_action(ID, action);
            assert_eq!(field.selection(), Some(1..3), "é, two bytes long");
            let request = ActionRequest {
                action: Action::SetValue,
                data: Some(ActionData::Value("new".into())),
                target_node: node_id(ID),
                target_tree: TreeId::ROOT,
            };
            let action = access_action(&request, &frame.access).expect("an action");
            field.access_action(ID, action);
            assert_eq!(field.text(), "new");
        }
    }

    #[test]
    fn test_a_reader_goes_through_code_but_edits_only_an_editable_view() {
        let mut view = CodeView::new("fn a() {\r\n\tb();\r\n}\r\n");
        let theme = Theme::dark();
        let (tree, frame) = read(|frame, rect| {
            view.draw(frame, rect, &theme);
            view.access(frame, ID);
        });
        let node = widget_in(&tree);
        let second = node.document_range().start().forward_to_line_start();
        let mut line = second.to_degenerate_range();
        line.set_end(second.forward_to_line_end());
        assert_eq!(line.text(), "\tb();\r\n");
        view.access_action(ID, select(&frame, second, second.forward_to_word_start()));
        assert_eq!(view.selected_text(), Some("\t"));
        let text = "x".to_owned();
        let replace = AccessAction::SetText(crate::AccessText { id: ID, text });
        view.access_action(ID, replace.clone());
        assert_eq!(view.line_count(), 4, "read-only");
        view.set_editable(true);
        view.access_action(ID, replace);
        assert_eq!(view.text(), "x");
    }

    #[test]
    fn test_words_start_where_letters_do_and_not_inside_one_a_line_breaks() {
        assert_eq!(word_starts("ab, cd_e  f", ""), [0, 4, 10]);
        assert_eq!(word_starts("de f", "abc"), [3]);
    }

    #[test]
    fn test_right_to_left_characters_are_placed_from_the_right() {
        let mut node = Node::new(Role::TextRun);
        let rect = Rect::new(10.0, 0.0, 100.0, 20.0);
        // Two characters eight pixels wide, the first at the right edge.
        set_places(&mut node, "אב", rect, false, |range| {
            let start = 110.0 - range.start as f32 * 4.0;
            Some((start, start - 8.0))
        });
        assert_eq!(node.text_direction(), Some(TextDirection::RightToLeft));
        assert_eq!(node.character_positions(), Some(&[0.0, 8.0][..]));
        assert_eq!(node.character_widths(), Some(&[8.0, 8.0][..]));
    }
}
