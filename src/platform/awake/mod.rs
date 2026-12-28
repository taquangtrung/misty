//! Keeping the screen awake while a window asks for it, through what each
//! system has for apps that show something to watch. On X11 and Wayland the
//! window layer asks as well, for desktops without the service asked here.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
mod screen_saver;

#[cfg(target_os = "macos")]
use macos::Hold;
#[cfg(target_os = "windows")]
use windows::Hold;

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
use screen_saver::Hold;

// ========================================================================
// Data Structures
// ========================================================================

/// Keeps the screen awake when told to, and lets it sleep once dropped.
#[derive(Debug, Default)]
pub(crate) struct Awake(Option<Hold>);

// ========================================================================
// Awake Implementations
// ========================================================================

impl Awake {
    /// Keeps the screen awake from here on (`true`) or no longer.
    pub(crate) fn keep(&mut self, awake: bool) {
        if awake != self.0.is_some() {
            self.0 = awake.then(Hold::new);
        }
    }
}
