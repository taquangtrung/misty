//! What a restart by a development watcher keeps: where the app's first
//! window was and whether it had the keyboard, so a rebuilt app takes the
//! old one's place without pulling the user out of another window.

use std::path::PathBuf;
use std::{env, fs};

use super::super::app::window::{WindowGeometry, WindowOptions};

// ========================================================================
// Constants
// ========================================================================

/// The environment variable naming the file the window's place is kept in,
/// set by what restarts the app; empty or missing at the first start.
const RESTART_FILE: &str = "MISTY_RESTART_FILE";

/// The line after the geometry of a window that had the keyboard.
const FOCUSED: &str = "focused";

// ========================================================================
// Data Structures
// ========================================================================

/// The file a restart reads, and the window's place as last written to it.
#[derive(Debug)]
pub(crate) struct Restart {
    /// The file.
    file: PathBuf,
    /// The place in it, or `None` before the first start wrote one.
    place: Option<Place>,
}

/// Where a window is, and whether it has the keyboard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Place {
    /// Whether it has the keyboard.
    pub(crate) focused: bool,
    /// Where it is and how big.
    pub(crate) geometry: WindowGeometry,
}

// ========================================================================
// Restart Implementations
// ========================================================================

impl Restart {
    /// What the environment says of restarts: `None` for an app nothing
    /// restarts, as every one a user starts.
    pub(crate) fn from_env() -> Option<Self> {
        env::var_os(RESTART_FILE).map(|file| Self::new(file.into()))
    }

    /// Restarts kept in `file`, with the place it holds, if any.
    fn new(file: PathBuf) -> Self {
        let place = fs::read_to_string(&file)
            .ok()
            .and_then(|text| Place::read(&text));
        Self { file, place }
    }

    /// `options` with the window where the app before this one left it,
    /// and with the keyboard only if it had it there.
    pub(crate) fn reopen(&self, options: WindowOptions) -> WindowOptions {
        match self.place {
            Some(place) => options
                .with_geometry(place.geometry)
                .with_active(place.focused),
            None => options,
        }
    }

    /// Keeps `place` for the next start, writing it only when it changed.
    /// A failure is logged, and the next start opens as a first one does.
    pub(crate) fn keep(&mut self, place: Place) {
        if self.place == Some(place) {
            return;
        }
        self.place = Some(place);
        if let Err(error) = fs::write(&self.file, place.written()) {
            log::warn!("a restart will not find the window's place: {error}");
        }
    }
}

// ========================================================================
// Place Implementations
// ========================================================================

impl Place {
    /// The place `text` writes, or `None` when it is not one.
    fn read(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let geometry = lines.next()?.parse().ok()?;
        Some(Self {
            focused: lines.next() == Some(FOCUSED),
            geometry,
        })
    }

    /// The place as [`Place::read`] reads it.
    fn written(self) -> String {
        match self.focused {
            true => format!("{}\n{FOCUSED}\n", self.geometry),
            false => format!("{}\n", self.geometry),
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::process;

    use super::super::super::app::window::{Position, Size};
    use super::*;

    #[test]
    fn test_a_restart_opens_where_the_window_was_with_the_keyboard_only_if_it_had_it() {
        let file = env::temp_dir().join(format!("misty-restart-{}", process::id()));
        let options = || WindowOptions::new("t");
        let mut first = Restart::new(file.clone());
        assert_eq!(first.reopen(options()), options(), "nothing kept yet");
        for focused in [true, false] {
            let geometry = WindowGeometry {
                maximized: false,
                position: Some(Position::new(40, 30)),
                size: Size::new(500, 400),
            };
            first.keep(Place { focused, geometry });
            let next = Restart::new(file.clone()).reopen(options());
            assert_eq!(next, options().with_geometry(geometry).with_active(focused));
        }
        fs::remove_file(&file).expect("the file kept");
    }
}
