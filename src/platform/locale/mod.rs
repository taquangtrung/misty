//! The language and the region the user set for the whole system.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
use macos::{dates, language, numbers};
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use unix::{dates, language, numbers};
#[cfg(target_os = "windows")]
use windows::{dates, language, numbers};

use super::super::base::region::Region;

// ========================================================================
// Region Implementations
// ========================================================================

impl Region {
    /// How the user's region writes dates and numbers, as they set it for
    /// the system: by `LC_TIME` and `LC_NUMERIC` on Linux, in the settings
    /// for region and formats elsewhere. [`Region::ISO`] where nothing is
    /// set or known. Read once as the app starts:
    ///
    /// ```no_run
    /// use misty::{Region, Strings, Theme, system_language};
    ///
    /// let language = system_language().unwrap_or_default();
    /// let theme = Theme {
    ///     region: Region::system(),
    ///     strings: Strings::english().with_dates_of(&language),
    ///     ..Theme::dark()
    /// };
    /// ```
    pub fn system() -> Self {
        let of = |name: Option<String>| Self::of(&name?);
        let dated = of(dates()).unwrap_or(Self::ISO);
        let numbered = of(numbers()).unwrap_or(Self::ISO);
        Self {
            decimal_point: numbered.decimal_point,
            ..dated
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The language the user reads the system in, as the system names it
/// (`de_DE.UTF-8`, `de-DE`), to choose the app's words by; `None` where none
/// is set.
/// [`Strings::with_dates_of`](crate::Strings::with_dates_of) and
/// [`PluralRule::of`](crate::PluralRule::of) take such a name.
pub fn system_language() -> Option<String> {
    language()
}
