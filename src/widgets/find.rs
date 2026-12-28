//! Finding text: [`find_matches`] and [`highlight_matches`], for an app
//! that searches its own rows, and [`Find`], a search through a widget's
//! text, the matches it found and the one stepped to, shared by the views that search their text (the
//! code view, the rich text view). What a match is (a byte range, a range
//! in one paragraph) and how the current one is scrolled into view stay
//! with each widget.

use std::ops::Range;

use super::super::base::styled::{Span, StyledText};
use super::super::base::theme::ThemeToken;

// ========================================================================
// Data Structures
// ========================================================================

/// How the case of letters counts in a search ([`find_matches`],
/// [`FindCard`](super::FindCard)).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum FindCase {
    /// Letters match in either case.
    Insensitive,
    /// Letters match only in the same case.
    Sensitive,
    /// Letters match in either case, unless the query has an uppercase
    /// letter: `error` finds `Error`, and `Error` only itself.
    #[default]
    Smart,
}

/// A search and its matches, of type `M`, in reading order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Find<M> {
    /// How the case of letters counts.
    case: FindCase,
    /// The match stepped to, or `None` when there are none.
    current: Option<usize>,
    /// Every match, in reading order.
    matches: Vec<M>,
    /// What is searched for.
    query: String,
}

// ========================================================================
// FindCase Implementations
// ========================================================================

impl FindCase {
    /// The case a search goes to from this one as the user cycles it:
    /// smart, sensitive, insensitive, and round again.
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Insensitive => Self::Smart,
            Self::Sensitive => Self::Insensitive,
            Self::Smart => Self::Sensitive,
        }
    }

    /// Whether letters of `query` match only in the same case.
    fn is_exact(self, query: &str) -> bool {
        match self {
            Self::Insensitive => false,
            Self::Sensitive => true,
            Self::Smart => query.chars().any(char::is_uppercase),
        }
    }
}

// ========================================================================
// Find Implementations
// ========================================================================

impl<M> Find<M> {
    /// A search for `query` that found `matches`; the current one is the
    /// first `is_start` accepts (the first at the cursor, or in sight), or
    /// the first of all when it accepts none.
    pub(crate) fn new(
        query: &str,
        case: FindCase,
        matches: Vec<M>,
        is_start: impl Fn(&M) -> bool,
    ) -> Self {
        let current = matches
            .iter()
            .position(is_start)
            .or_else(|| (!matches.is_empty()).then_some(0));
        Self {
            case,
            current,
            matches,
            query: query.to_owned(),
        }
    }

    /// How the case of letters counts.
    pub(crate) fn case(&self) -> FindCase {
        self.case
    }

    /// What is searched for.
    pub(crate) fn query(&self) -> &str {
        &self.query
    }

    /// Every match, in reading order.
    pub(crate) fn matches(&self) -> &[M] {
        &self.matches
    }

    /// The index of the current match, or `None` when there are none.
    pub(crate) fn current(&self) -> Option<usize> {
        self.current
    }

    /// The current match, or `None` when there are none.
    pub(crate) fn current_match(&self) -> Option<&M> {
        self.matches.get(self.current?)
    }

    /// Moves the current match `delta` matches, wrapping round either end;
    /// with none current, a step forward lands on the first and a step back
    /// on the last. Returns whether there was a match to step to.
    pub(crate) fn step(&mut self, delta: isize) -> bool {
        let count = self.matches.len() as isize;
        if count == 0 {
            return false;
        }
        let from = self
            .current
            .map_or(if delta > 0 { -1 } else { 0 }, |current| current as isize);
        self.current = Some((from + delta).rem_euclid(count) as usize);
        true
    }
}

impl Find<Range<usize>> {
    /// Follows a change of the text searched: whole lines, the bytes `old`,
    /// now end at `new_end` and hold the matches `found`, and what comes
    /// after them moved along.
    pub(crate) fn follow(&mut self, old: Range<usize>, new_end: usize, found: Vec<Range<usize>>) {
        let first = self
            .matches
            .partition_point(|found| found.start < old.start);
        let last = self.matches.partition_point(|found| found.start < old.end);
        for after in &mut self.matches[last..] {
            *after = after.start - old.end + new_end..after.end - old.end + new_end;
        }
        let count = found.len();
        self.matches.splice(first..last, found);
        self.current = self
            .current
            .map(|current| match current {
                current if current < first => current,
                current if current >= last => current - last + first + count,
                _ => first,
            })
            .filter(|&current| current < self.matches.len());
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The byte ranges of `text` that match `query`, in order and not
/// overlapping; an empty query matches nothing.
///
/// ```
/// use misty::widgets::{FindCase, find_matches};
///
/// assert_eq!(find_matches("Error, error", "error", FindCase::Smart), [0..5, 7..12]);
/// assert_eq!(find_matches("Error, error", "Error", FindCase::Smart), [0..5]);
/// ```
pub fn find_matches(text: &str, query: &str, case: FindCase) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    if case.is_exact(query) {
        return text
            .match_indices(query)
            .map(|(start, found)| start..start + found.len())
            .collect();
    }
    let folded: Vec<char> = query.chars().collect();
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let mut ranges = Vec::new();
    let mut next_start = 0;
    for (start, _) in text.char_indices() {
        if start < next_start {
            continue;
        }
        let mut chars = text[start..].char_indices();
        let matched = folded
            .iter()
            .all(|wanted| chars.next().is_some_and(|(_, found)| same(found, *wanted)));
        if matched {
            let end = chars.next().map_or(text.len(), |(index, _)| start + index);
            ranges.push(start..end);
            next_start = end;
        }
    }
    ranges
}

/// `text` with each of `matches` lit, for a row that shows what a search
/// found in it: on [`ThemeToken::SearchMatch`], and the one at index
/// `current`, the match stepped to, on [`ThemeToken::SearchCurrent`] in the
/// background's color, so it reads on it. `matches` are byte ranges of the
/// whole line, as [`find_matches`] gives them; one past the text or off a
/// char boundary is left out.
///
/// ```
/// use misty::widgets::{FindCase, RowContent, find_matches, highlight_matches};
/// use misty::{StyledText, ThemeToken};
///
/// let name = "error.log";
/// let matches = find_matches(name, "err", FindCase::Smart);
/// let line = StyledText::plain(name, ThemeToken::Foreground.into());
/// let row = RowContent::styled(highlight_matches(&line, &matches, None));
/// # let _ = row;
/// ```
pub fn highlight_matches(
    text: &StyledText,
    matches: &[Range<usize>],
    current: Option<usize>,
) -> StyledText {
    let mut lit = match text.has_ellipsis() {
        true => StyledText::new().with_ellipsis(),
        false => StyledText::new(),
    };
    // Where the span starts in the line.
    let mut offset = 0;
    for span in text.spans() {
        let part = |range: Range<usize>| {
            let text = span.text.get(range).filter(|part| !part.is_empty())?;
            Some(Span {
                text: text.to_owned(),
                ..span.clone()
            })
        };
        let mut done = 0;
        for (index, found) in matches.iter().enumerate() {
            let start = found.start.saturating_sub(offset).max(done);
            let end = found.end.saturating_sub(offset).min(span.text.len());
            let Some(matched) = part(start..end) else {
                continue;
            };
            if let Some(before) = part(done..start) {
                lit.push(before);
            }
            lit.push(match current == Some(index) {
                true => Span {
                    color: ThemeToken::Background.into(),
                    ..matched.background(ThemeToken::SearchCurrent)
                },
                false => matched.background(ThemeToken::SearchMatch),
            });
            done = end;
        }
        if let Some(rest) = part(done..span.text.len()) {
            lit.push(rest);
        }
        offset += span.text.len();
    }
    lit
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;
    use crate::base::color::Rgba;
    use crate::base::geometry::{Point, Rect};
    use crate::base::theme::{LabelFont, Theme};
    use crate::widgets::label::draw_styled_label;

    #[test]
    fn test_case_folding_matches_whole_characters() {
        let folded = find_matches("Straße STRASSE", "straße", FindCase::Insensitive);
        assert_eq!(folded.first(), Some(&(0..7)));
        assert_eq!(folded.len(), 1, "ß is no ss, character by character");
        assert_eq!(
            find_matches("aAa", "a", FindCase::Insensitive),
            [0..1, 1..2, 2..3]
        );
        assert_eq!(
            find_matches("aaaa", "aa", FindCase::Sensitive),
            [0..2, 2..4],
            "never overlapping"
        );
    }

    #[test]
    fn test_stepping_wraps_round_both_ends() {
        let mut find = Find::new("a", FindCase::Smart, vec![10, 20, 30], |&at| at >= 25);
        assert_eq!(find.current(), Some(2), "the first at the start");
        assert!(find.step(1));
        assert_eq!(find.current(), Some(0), "past the last to the first");
        assert!(find.step(-1));
        assert_eq!(
            find.current_match(),
            Some(&30),
            "before the first to the last"
        );
        let mut none = Find::new("a", FindCase::Smart, Vec::<usize>::new(), |_| true);
        assert!(!none.step(1), "nothing to step to");
        assert_eq!(none.current(), None);
    }

    #[test]
    fn test_smart_case_is_exact_only_for_a_query_with_an_uppercase_letter() {
        let found = |query, case| -> Vec<(usize, usize)> {
            let matches = find_matches("Error error", query, case).into_iter();
            matches.map(|found| (found.start, found.end)).collect()
        };
        assert_eq!(found("error", FindCase::Smart), [(0, 5), (6, 11)]);
        assert_eq!(found("Error", FindCase::Smart), [(0, 5)]);
        assert_eq!(found("Error", FindCase::Insensitive), [(0, 5), (6, 11)]);
        assert_eq!(found("error", FindCase::Sensitive), [(6, 11)]);
        for case in [FindCase::Insensitive, FindCase::Sensitive] {
            assert_eq!(found("", case), [], "nothing is searched for");
        }
        // Its lowercase form is a letter and a mark, two characters.
        assert_eq!(
            find_matches("İx x", "X", FindCase::Insensitive),
            [2..3, 4..5]
        );
    }

    #[test]
    fn test_a_lit_match_keeps_the_styles_it_crosses_and_every_character() {
        let line = StyledText::new()
            .with(Span::new("fix ", ThemeToken::Muted.into()))
            .with(Span::new("the bug", ThemeToken::Accent.into()).bold())
            .with_ellipsis();
        let lit = highlight_matches(&line, &[2..7, 8..11, 11..99], Some(1));
        let shown: Vec<_> = lit
            .spans()
            .iter()
            .map(|span| (span.text.as_str(), span.color, span.bold, span.background))
            .collect();
        let (muted, accent) = (ThemeToken::Muted.into(), ThemeToken::Accent.into());
        let found = Some(ThemeToken::SearchMatch.into());
        let current = Some(ThemeToken::SearchCurrent.into());
        assert_eq!(
            shown,
            [
                ("fi", muted, false, None),
                ("x ", muted, false, found),
                ("the", accent, true, found),
                (" ", accent, true, None),
                ("bug", ThemeToken::Background.into(), true, current),
            ]
        );
        assert!(lit.has_ellipsis(), "still cut with an ellipsis");
    }

    #[test]
    fn test_a_lit_match_shows_in_a_row_in_either_font_selected_or_not() {
        for theme in [Theme::dark(), Theme::light()] {
            for color in [theme.search_match, theme.search_current] {
                for row in [theme.background, theme.selected_row] {
                    let apart = color.contrast(row);
                    assert!(apart > 1.05, "{color:?} on {row:?}: {apart}");
                }
            }
            let line = StyledText::plain("a needle", ThemeToken::Foreground.into());
            let matches = find_matches("a needle", "needle", FindCase::Smart);
            let lit = highlight_matches(&line, &matches, None);
            for font in [LabelFont::Cells, LabelFont::Proportional] {
                let theme = Theme {
                    label_font: font,
                    ..theme.clone()
                };
                let drawn = offscreen::render(200, 40, |frame| {
                    frame.clear(Rgba::from(theme.selected_row));
                    let bounds = frame.bounds();
                    draw_styled_label(frame, &theme, &lit, Point::new(0.0, 0.0), bounds);
                });
                let Some(snapshot) = drawn else {
                    return;
                };
                let whole = Rect::new(0.0, 0.0, 200.0, 40.0);
                let is_lit = snapshot.contains_color(whole, theme.search_match);
                assert!(is_lit, "{font:?}");
            }
        }
    }
}
