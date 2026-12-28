//! The locale as the C library reads it: from the environment.

use std::env;

// ========================================================================
// Constants
// ========================================================================

/// The variable set over all others, and the one for what has none.
const ALL: &str = "LC_ALL";
const REST: &str = "LANG";

/// The variables for the words, dates, and numbers.
const WORDS: &str = "LC_MESSAGES";
const DATES: &str = "LC_TIME";
const NUMBERS: &str = "LC_NUMERIC";

/// The names of the C library's own locale, which is nobody's language.
const NOBODYS: [&str; 2] = ["C", "POSIX"];

// ========================================================================
// Functions
// ========================================================================

/// The locale of the words.
pub(super) fn language() -> Option<String> {
    named(WORDS, |name| env::var(name).ok())
}

/// The locale of the dates.
pub(super) fn dates() -> Option<String> {
    named(DATES, |name| env::var(name).ok())
}

/// The locale of the numbers.
pub(super) fn numbers() -> Option<String> {
    named(NUMBERS, |name| env::var(name).ok())
}

/// The locale for what the variable `kind` names, `get` giving what each is
/// set to: the first that is set to anything, as the C library takes it.
fn named(kind: &str, get: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut set = [ALL, kind, REST].into_iter().filter_map(get);
    let locale = set.find(|locale| !locale.is_empty())?;
    let name = locale.split('.').next().unwrap_or(&locale);
    (!NOBODYS.contains(&name)).then_some(locale)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_the_more_particular_variable_goes_before_the_rest() {
        let desktop = |name: &str| match name {
            ALL => Some(String::new()),
            DATES => Some("de_DE.UTF-8".to_owned()),
            REST => Some("en_US.UTF-8".to_owned()),
            _ => None,
        };
        assert_eq!(named(DATES, desktop).as_deref(), Some("de_DE.UTF-8"));
        assert_eq!(named(NUMBERS, desktop).as_deref(), Some("en_US.UTF-8"));
        let forced = |name: &str| (name != DATES).then(|| "C.UTF-8".to_owned());
        assert_eq!(named(DATES, forced), None);
    }
}
