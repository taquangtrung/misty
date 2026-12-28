//! The activity macOS has an app begin to keep the screen lit.

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

// ========================================================================
// Constants
// ========================================================================

/// What `pmset -g assertions` says the screen is awake for.
const REASON: &str = "Showing something to watch";

// ========================================================================
// Data Structures
// ========================================================================

/// Keeps the screen awake until dropped.
#[derive(Debug)]
pub(crate) struct Hold(Retained<ProtocolObject<dyn NSObjectProtocol>>);

// ========================================================================
// Hold Implementations
// ========================================================================

impl Hold {
    /// Has macOS keep the screen awake.
    pub(crate) fn new() -> Self {
        let options =
            NSActivityOptions::UserInitiated | NSActivityOptions::IdleDisplaySleepDisabled;
        let reason = NSString::from_str(REASON);
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &reason))
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        // SAFETY: the activity is one that `beginActivityWithOptions:reason:`
        // gave, ended once.
        #[allow(unsafe_code)]
        unsafe {
            NSProcessInfo::processInfo().endActivity(&self.0);
        }
    }
}
