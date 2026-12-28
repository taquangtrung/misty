//! Hearing that the user's session ends, as they log out or turn the
//! computer off, in time for the app to save. On macOS the window layer
//! hears of it, from the same call that quits the app.

#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod linux;

use std::sync::mpsc::Sender;
#[cfg(not(target_os = "macos"))]
use std::sync::mpsc::channel;
#[cfg(not(target_os = "macos"))]
use std::time::Duration;

// ========================================================================
// Constants
// ========================================================================

/// How long the end of the session waits for the app at most: a little less
/// than the five seconds after which the systems go on without it.
#[cfg(not(target_os = "macos"))]
const PATIENCE: Duration = Duration::from_millis(4_500);

// ========================================================================
// Data Structures
// ========================================================================

/// The end of the session, held up until this is dropped.
#[derive(Debug)]
pub(crate) struct SessionEnd {
    /// Ends the wait as it is dropped; nothing is sent.
    _until: Sender<()>,
}

// ========================================================================
// Functions
// ========================================================================

/// Has `tell` given each end of the session from here on, on a thread of
/// its own, and holds the end up until `tell` has dropped it. The user may
/// call an end off, so there can be several.
#[cfg(not(target_os = "macos"))]
pub(crate) fn watch(tell: impl Fn(SessionEnd) + Clone + Send + 'static) {
    let hold_up = move || {
        let (until, dropped) = channel();
        tell(SessionEnd { _until: until });
        // Nothing is ever sent, so this ends as the other side is dropped,
        // or with the patience.
        let _ = dropped.recv_timeout(PATIENCE);
    };
    #[cfg(target_os = "windows")]
    windows::watch(hold_up);
    #[cfg(not(target_os = "windows"))]
    linux::watch(hold_up);
}
