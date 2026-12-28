//! What the program running is called.

use std::env;

// ========================================================================
// Constants
// ========================================================================

/// What an app is called whose program has no name.
const FALLBACK_NAME: &str = "misty";

// ========================================================================
// Functions
// ========================================================================

/// The name of the program running.
pub(crate) fn program_name() -> String {
    let program = env::current_exe().ok();
    let name = program.as_ref().and_then(|program| program.file_name());
    name.map_or_else(
        || FALLBACK_NAME.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}
