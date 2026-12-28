//! What Windows has a thread say to keep the screen lit.

use windows_sys::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, EXECUTION_STATE,
    SetThreadExecutionState,
};

// ========================================================================
// Data Structures
// ========================================================================

/// Keeps the screen awake until dropped, on the thread that made it.
#[derive(Debug)]
pub(crate) struct Hold;

// ========================================================================
// Hold Implementations
// ========================================================================

impl Hold {
    /// Has Windows keep the screen awake.
    pub(crate) fn new() -> Self {
        say(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
        Self
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        say(ES_CONTINUOUS);
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Tells Windows what this thread needs from here on.
fn say(needs: EXECUTION_STATE) {
    // SAFETY: takes a number only.
    #[allow(unsafe_code)]
    let before = unsafe { SetThreadExecutionState(needs) };
    if before == 0 {
        log::warn!("Windows did not take whether the screen is to stay awake");
    }
}
