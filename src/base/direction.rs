//! [`LayoutDirection`]: which side a window is read from, carried by the
//! [`Theme`](super::theme::Theme) so every view lays itself out alike.

// ========================================================================
// Constants
// ========================================================================

/// What separates the parts of a language's name: `-` in a language tag, the
/// others in the names systems give (`ar_EG.UTF-8`).
const NAME_SEPARATORS: [char; 4] = ['-', '_', '.', '@'];

/// How many letters name a script in a language's name.
const SCRIPT_LETTERS: usize = 4;

/// The languages written from right to left unless their name says another
/// script.
const RIGHT_TO_LEFT_LANGUAGES: [&str; 14] = [
    "ar", "arc", "ckb", "dv", "fa", "he", "iw", "nqo", "ps", "sd", "syr", "ug", "ur", "yi",
];

/// The scripts written from right to left.
const RIGHT_TO_LEFT_SCRIPTS: [&str; 6] = ["Adlm", "Arab", "Hebr", "Nkoo", "Syrc", "Thaa"];

// ========================================================================
// Data Structures
// ========================================================================

/// Which side a window's [`view`](crate::view) tree starts from, set in
/// [`Theme::direction`](crate::Theme::direction).
///
/// Right to left, everything is laid out as if seen in a mirror: a sidebar
/// is at the right, a menu opens to the left, a list's scrollbar is at the
/// left, and the Left arrow goes on where Right does otherwise. What is not
/// turned around: text, which its own letters give a direction, pictures,
/// and what is always read from the left, as code, bytes, and charts are.
///
/// An app says everything as for left to right: a row's first element is its
/// first in either direction, and positions and sizes given to callbacks
/// count from the side the window starts from.
///
/// ```
/// use misty::{LayoutDirection, Theme};
///
/// let theme = Theme {
///     direction: LayoutDirection::of_language("ar-EG"),
///     ..Theme::dark()
/// };
/// assert_eq!(theme.direction, LayoutDirection::RightToLeft);
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum LayoutDirection {
    /// From the left, as English is read.
    #[default]
    LeftToRight,
    /// From the right, as Arabic, Hebrew, and Persian are read.
    RightToLeft,
}

// ========================================================================
// LayoutDirection Implementations
// ========================================================================

impl LayoutDirection {
    /// The direction of the language `name`, a language tag (`he-IL`,
    /// `uz-Arab`) or a name as systems give it (`ar_EG.UTF-8`): that of the
    /// script it names, else of the one the language is usually written in.
    /// Left to right for a name it does not know.
    pub fn of_language(name: &str) -> Self {
        let mut parts = name.split(NAME_SEPARATORS);
        let language = parts.next().unwrap_or_default();
        let is_among =
            |known: &[&str], part: &str| known.iter().any(|known| known.eq_ignore_ascii_case(part));
        let script = parts.next().filter(|part| {
            part.len() == SCRIPT_LETTERS && part.bytes().all(|byte| byte.is_ascii_alphabetic())
        });
        let is_right_to_left = match script {
            Some(script) => is_among(&RIGHT_TO_LEFT_SCRIPTS, script),
            None => is_among(&RIGHT_TO_LEFT_LANGUAGES, language),
        };
        match is_right_to_left {
            true => Self::RightToLeft,
            false => Self::LeftToRight,
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_script_in_the_name_decides_over_the_language() {
        let is_right_to_left =
            |name| LayoutDirection::of_language(name) == LayoutDirection::RightToLeft;
        for name in ["ar", "he-IL", "fa_IR.UTF-8", "AR-eg", "uz-Arab-AF"] {
            assert!(is_right_to_left(name), "{name}");
        }
        for name in ["", "C", "en_US.UTF-8", "ar-Latn", "ku-TR", "arn"] {
            assert!(!is_right_to_left(name), "{name}");
        }
    }
}
