//! What a drag gives other apps, in the kinds desktop apps ask for.

use super::super::{DragData, format_uri_list};

// ========================================================================
// Constants
// ========================================================================

/// The kinds a list of files is given as.
const FILE_KINDS: [&str; 1] = [FILE_LIST];

/// The kinds text is given as, the first the one most apps ask for.
const TEXT_KINDS: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

/// The kind of a list of files.
pub(crate) const FILE_LIST: &str = "text/uri-list";

// ========================================================================
// DragData Implementations
// ========================================================================

impl DragData {
    /// The names of the kinds it is given as, three at most.
    pub(crate) fn kinds(&self) -> &'static [&'static str] {
        match self {
            Self::Files(_) => &FILE_KINDS,
            Self::Text(_) => &TEXT_KINDS,
        }
    }

    /// What an app that asks for any of its kinds is given.
    pub(crate) fn contents(&self) -> String {
        match self {
            Self::Files(files) => format_uri_list(files),
            Self::Text(text) => text.clone(),
        }
    }
}
