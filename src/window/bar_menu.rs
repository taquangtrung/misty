//! The menus of the system's menu bar.

use super::{KeyName, Modifiers};

// ========================================================================
// Data Structures
// ========================================================================

/// One menu of the menu bar.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BarMenu {
    /// Its lines from the top, `None` being one between groups.
    pub(crate) lines: Vec<Option<BarLine>>,
    pub(crate) title: String,
}

/// One item of a menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BarLine {
    pub(crate) is_enabled: bool,
    /// The key shown beside it, which goes to the window all the same.
    pub(crate) key: Option<BarKey>,
    pub(crate) title: String,
}

/// A key as a menu shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BarKey {
    pub(crate) modifiers: Modifiers,
    pub(crate) name: KeyName,
}
