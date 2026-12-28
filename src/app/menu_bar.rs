//! The menus an app gives the system's menu bar, along the top of the
//! screen on macOS: [`BarMenu`]s of [`BarEntry`]s, which a
//! [`CommandRegistry`](crate::widgets::CommandRegistry) makes from the
//! app's commands.

use super::super::base::key::Key;

// ========================================================================
// Data Structures
// ========================================================================

/// One menu of the system's menu bar, such as File. Made from command ids
/// by [`CommandRegistry::menu_bar`](crate::widgets::CommandRegistry::menu_bar)
/// and shown by [`App::menu_bar`](crate::App::menu_bar).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BarMenu {
    /// Its lines, from the top.
    pub entries: Vec<BarEntry>,
    /// Its name in the bar.
    pub title: String,
}

/// One line of a [`BarMenu`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BarEntry {
    /// A command.
    Item(BarItem),
    /// A line between groups of commands.
    Separator,
}

/// A command in a [`BarMenu`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BarItem {
    /// Whether it can be chosen now.
    pub enabled: bool,
    /// What names the command to the app: `file.open`.
    pub id: &'static str,
    /// The key shown beside it, which still comes to the app as a key
    /// press; a command run by keys in a row shows none.
    pub key: Option<Key>,
    /// Whether choosing it presses its key where the keyboard is, rather
    /// than running the command: copy, paste, undo, and the like, which a
    /// focused text field does to its own text
    /// ([`Command::local_only`](crate::widgets::Command::local_only)).
    pub local_only: bool,
    /// What the menu calls it.
    pub title: String,
}

// ========================================================================
// BarItem Implementations
// ========================================================================

#[cfg(any(target_os = "macos", test, feature = "testing"))]
impl BarItem {
    /// The key that choosing it presses, or `None` to run its command.
    pub(crate) fn pressed_key(&self) -> Option<Key> {
        self.key.filter(|_| self.local_only)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The commands of `menus`, in the order they show.
#[cfg(any(target_os = "macos", test, feature = "testing"))]
pub(crate) fn items(menus: &[BarMenu]) -> impl Iterator<Item = &BarItem> {
    let entries = menus.iter().flat_map(|menu| &menu.entries);
    entries.filter_map(|entry| match entry {
        BarEntry::Item(item) => Some(item),
        BarEntry::Separator => None,
    })
}
