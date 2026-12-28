//! The user's [`Appearance`] settings where winit cannot read them: on
//! Linux and the BSDs, the desktop portal's (the `portal` module), read
//! once at start and watched for changes. On Windows and macOS the runtime
//! takes light or dark from winit, and high contrast and less motion from
//! here, at start and again as a window gains the keyboard: a user comes
//! back from the system's settings that way.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
mod portal;

use super::super::base::appearance::Appearance;

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
pub(crate) use portal::{button_layout, read, watch};

#[cfg(target_os = "macos")]
pub(crate) use macos::refresh;
#[cfg(target_os = "windows")]
pub(crate) use windows::refresh;

#[cfg(all(
    feature = "icon-theme",
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
pub(crate) use portal::icon_theme_name;

// ========================================================================
// Functions
// ========================================================================

/// The user's appearance as the system reports it beyond winit.
#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
)))]
pub(crate) fn read() -> Appearance {
    refresh(Appearance::default())
}

/// `appearance` with what the system does not tell of as it changes read
/// again: nothing on this platform, whose changes are watched or unknown.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) fn refresh(appearance: Appearance) -> Appearance {
    appearance
}

/// The buttons the desktop puts at each side of a title bar, where it lets
/// the user say: not on this platform.
#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
)))]
pub(crate) fn button_layout() -> Option<String> {
    None
}

/// Watches the system's appearance: nothing to watch on this platform,
/// where winit reports light or dark changing.
#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
)))]
pub(crate) fn watch(_start: Appearance, _changed: impl Fn(Appearance) + Send + 'static) {}
