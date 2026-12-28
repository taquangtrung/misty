//! The locale as macOS has it: the languages in the order the user prefers
//! them, and the region they chose apart from these.

use objc2_foundation::NSLocale;

// ========================================================================
// Functions
// ========================================================================

/// The language the user prefers.
pub(super) fn language() -> Option<String> {
    let preferred = NSLocale::preferredLanguages().firstObject()?;
    Some(preferred.to_string())
}

/// The locale of the dates.
pub(super) fn dates() -> Option<String> {
    Some(NSLocale::currentLocale().localeIdentifier().to_string())
}

/// The locale of the numbers, the same as that of the dates.
pub(super) fn numbers() -> Option<String> {
    dates()
}
