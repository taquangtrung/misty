//! [`Confirmation`]: what an app asks before an action the user started,
//! to be done or cancelled: plain data, as a [`Notice`](super::notice::Notice)
//! is, made anywhere in an app and shown by a
//! [`Dialog`](crate::widgets::Dialog) (`Dialog::confirm`) or the element
//! tree's `confirm`.
//!
//! Every confirmation says what a yes does in its title and on its yes
//! button ("Move to Trash?", "Move to Trash"), so the answer reads without
//! the message, and says whether that yes destroys something: a
//! destructive one warns, and its yes is drawn in the danger color.

// ========================================================================
// Constants
// ========================================================================

/// What the button that cancels a confirmation says.
pub(crate) const CANCEL_LABEL: &str = "Cancel";

/// The letter that presses a confirmation's Cancel, shown on it.
pub(crate) const CANCEL_LETTER: char = 'c';

/// The letter every confirmation's yes takes too, unshown.
pub(crate) const YES_ALIAS: char = 'y';

/// The letter every confirmation's Cancel takes too, unshown.
pub(crate) const NO_ALIAS: char = 'n';

// ========================================================================
// Data Structures
// ========================================================================

/// A question asked before an action: its yes does the action, its Cancel
/// leaves things as they are.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Confirmation {
    /// Whether a yes loses something (edits, files, a running program).
    destructive: bool,
    /// What a yes does and what it costs, under the title; paragraphs are
    /// apart at a blank line.
    message: String,
    /// The question, asking in a few words what a yes does.
    title: String,
    /// What the yes button says: the action, never "Yes".
    yes: String,
}

// ========================================================================
// Confirmation Implementations
// ========================================================================

impl Confirmation {
    /// A question titled `title`, saying `message`, whose yes button says
    /// `yes`, for an action that loses nothing.
    pub fn new(
        title: impl Into<String>,
        message: impl Into<String>,
        yes: impl Into<String>,
    ) -> Self {
        Self {
            destructive: false,
            message: message.into(),
            title: title.into(),
            yes: yes.into(),
        }
    }

    /// A question as [`Confirmation::new`] makes one, for an action that
    /// loses something: the dialog warns, and its yes is drawn in the
    /// danger color.
    pub fn destructive(
        title: impl Into<String>,
        message: impl Into<String>,
        yes: impl Into<String>,
    ) -> Self {
        Self {
            destructive: true,
            ..Self::new(title, message, yes)
        }
    }

    /// Whether a yes loses something.
    pub fn is_destructive(&self) -> bool {
        self.destructive
    }

    /// What a yes does and what it costs.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The message's paragraphs, apart at blank lines, empty ones left
    /// out.
    pub fn paragraphs(&self) -> impl Iterator<Item = &str> {
        self.message
            .split("\n\n")
            .map(str::trim)
            .filter(|paragraph| !paragraph.is_empty())
    }

    /// The question.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// What the yes button says.
    pub fn yes(&self) -> &str {
        &self.yes
    }

    /// The letter that presses the yes button: its label's first letter,
    /// or `y` where that is no letter or is Cancel's.
    pub fn yes_letter(&self) -> char {
        self.yes
            .chars()
            .next()
            .map(|c| c.to_ascii_lowercase())
            .filter(|c| c.is_ascii_alphabetic() && *c != CANCEL_LETTER)
            .unwrap_or(YES_ALIAS)
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_the_yes_is_pressed_by_its_first_letter_unless_cancel_has_it() {
        let letter = |yes: &str| Confirmation::new("T?", "", yes).yes_letter();
        assert_eq!(letter("Discard"), 'd');
        assert_eq!(letter("Move to Trash"), 'm');
        assert_eq!(letter("Close"), 'y', "c is Cancel's");
        assert_eq!(letter("1 file"), 'y', "no letter");
    }

    #[test]
    fn test_a_message_reads_as_its_paragraphs() {
        let asked = Confirmation::destructive("T?", "one\n\n \n\ntwo\n", "Go");
        assert!(asked.is_destructive());
        assert_eq!(asked.paragraphs().collect::<Vec<_>>(), ["one", "two"]);
    }
}
