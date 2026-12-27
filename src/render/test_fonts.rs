//! The fonts misty's own tests draw in, the same on every machine: text in
//! an installed font is as wide as that machine's font makes it, and a test
//! of a layout would pass on one and fail on another.

use std::sync::Arc;

use glyphon::fontdb::{Database, Source};

// ========================================================================
// Constants
// ========================================================================

/// The font files, cut down to the characters tests draw.
const FILES: [&[u8]; 5] = [
    include_bytes!("../../tests/fonts/MistyTestMono-Bold.ttf"),
    include_bytes!("../../tests/fonts/MistyTestMono-Regular.ttf"),
    include_bytes!("../../tests/fonts/MistyTestSans-Bold.ttf"),
    include_bytes!("../../tests/fonts/MistyTestSans-Italic.ttf"),
    include_bytes!("../../tests/fonts/MistyTestSans-Regular.ttf"),
];

/// The monospace family among them, every glyph 0.6 em wide, so a cell of
/// the default font is a whole number of pixels.
const MONO_FAMILY: &str = "Misty Test Mono";

// ========================================================================
// Functions
// ========================================================================

/// Loads the fonts into `db` and sets its monospace text in theirs.
pub(super) fn load(db: &mut Database) {
    for file in FILES {
        db.load_font_source(Source::Binary(Arc::new(file)));
    }
    db.set_monospace_family(MONO_FAMILY);
}
