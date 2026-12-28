//! The locale as Windows has it: the language it is shown in, and the
//! region chosen for formats.

use windows_sys::Win32::Globalization::{
    GetUserDefaultLocaleName, GetUserDefaultUILanguage, LCIDToLocaleName,
};

// ========================================================================
// Constants
// ========================================================================

/// The longest name of a locale, its ending zero included: Windows'
/// `LOCALE_NAME_MAX_LENGTH`.
const NAME_LENGTH: usize = 85;

// ========================================================================
// Functions
// ========================================================================

/// The locale of the language Windows is shown in.
pub(super) fn language() -> Option<String> {
    let mut name = [0; NAME_LENGTH];
    // SAFETY: takes no parameter; then a buffer and how much it holds,
    // written to only during the call.
    #[allow(unsafe_code)]
    let length = unsafe {
        let language = u32::from(GetUserDefaultUILanguage());
        LCIDToLocaleName(language, name.as_mut_ptr(), NAME_LENGTH as i32, 0)
    };
    text_of(&name, length)
}

/// The locale of the formats.
pub(super) fn dates() -> Option<String> {
    let mut name = [0; NAME_LENGTH];
    // SAFETY: takes a buffer and how much it holds, written to only during
    // the call.
    #[allow(unsafe_code)]
    let length = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), NAME_LENGTH as i32) };
    text_of(&name, length)
}

/// The locale of the numbers, the same as that of the dates.
pub(super) fn numbers() -> Option<String> {
    dates()
}

/// The text in `name`, whose `length` Windows gave with the zero that ends
/// it, or as none when it failed.
fn text_of(name: &[u16], length: i32) -> Option<String> {
    let length = usize::try_from(length).ok()?.checked_sub(1)?;
    name.get(..length).map(String::from_utf16_lossy)
}
