//! What a drag gives other apps and brings from them, in the kinds desktop
//! apps ask for.

use super::super::{DragData, format_uri_list, parse_uri_list};

// ========================================================================
// Constants
// ========================================================================

/// The kinds a list of files is given as.
const FILE_KINDS: [&str; 1] = [FILE_LIST];

/// The kinds an image is taken as, the first the one it is given as.
const IMAGE_KINDS: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/tiff",
    "image/bmp",
    "image/gif",
];

/// The kinds text is given as, the first the one most apps ask for.
const TEXT_KINDS: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

/// The kind of a list of files.
const FILE_LIST: &str = "text/uri-list";

// ========================================================================
// DragData Implementations
// ========================================================================

impl DragData {
    /// The names of the kinds it is given as, three at most.
    pub(crate) fn kinds(&self) -> &'static [&'static str] {
        match self {
            Self::Files(_) => &FILE_KINDS,
            Self::Image(_) => &IMAGE_KINDS[..1],
            Self::Text(_) => &TEXT_KINDS,
        }
    }

    /// What an app that asks for any of its kinds is given.
    pub(crate) fn contents(&self) -> Vec<u8> {
        match self {
            Self::Files(files) => format_uri_list(files).into_bytes(),
            Self::Image(bytes) => bytes.clone(),
            Self::Text(text) => text.clone().into_bytes(),
        }
    }

    /// What `bytes`, given as `kind`, hold; `None` when that is nothing.
    /// Addresses that are no files here (a web page's) are text.
    pub(crate) fn read(kind: &str, bytes: &[u8]) -> Option<Self> {
        if IMAGE_KINDS.contains(&kind) {
            return (!bytes.is_empty()).then(|| Self::Image(bytes.to_vec()));
        }
        let text = String::from_utf8_lossy(bytes);
        let text = match kind == FILE_LIST {
            true => {
                let files = parse_uri_list(&text);
                if !files.is_empty() {
                    return Some(Self::Files(files));
                }
                let lines = text.lines().map(str::trim);
                let named = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
                named.collect::<Vec<_>>().join("\n")
            }
            // Some apps end it as C does.
            false => text.trim_end_matches('\0').replace("\r\n", "\n"),
        };
        (!text.is_empty()).then_some(Self::Text(text))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The kind to ask for of those `offers` says a drag has: its files before
/// its image, and that before its text.
pub(crate) fn kind_wanted(offers: impl Fn(&str) -> bool) -> Option<&'static str> {
    let kinds = FILE_KINDS.into_iter().chain(IMAGE_KINDS).chain(TEXT_KINDS);
    kinds.into_iter().find(|kind| offers(kind))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_drag_with_both_is_its_files_and_addresses_elsewhere_are_text() {
        let both = ["text/plain", FILE_LIST];
        assert_eq!(kind_wanted(|kind| both.contains(&kind)), Some(FILE_LIST));
        assert_eq!(kind_wanted(|kind| kind == "text/html"), None);
        let picture = ["text/plain", "image/jpeg"];
        let wanted = kind_wanted(|kind| picture.contains(&kind));
        assert_eq!(wanted, Some("image/jpeg"));
        let files = DragData::read(FILE_LIST, b"file:///tmp/a%20b\r\n");
        assert_eq!(files, Some(DragData::Files(vec!["/tmp/a b".into()])));
        let page = DragData::read(FILE_LIST, b"# a page\r\nhttps://example.org/\r\n");
        assert_eq!(page, Some(DragData::Text("https://example.org/".into())));
        let lines = DragData::read("text/plain", b"one\r\ntwo\0");
        assert_eq!(lines, Some(DragData::Text("one\ntwo".into())));
        assert_eq!(DragData::read("text/plain", b""), None);
    }
}
