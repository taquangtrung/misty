//! Files on the clipboard of X11 and Wayland with whether they were cut,
//! which file managers tell each other in kinds of their own.

use std::env;
use std::io::Read;
use std::path::{self, PathBuf};

use thiserror::Error;
use wl_clipboard_rs::copy::{self, MimeSource, Source};
use wl_clipboard_rs::paste::{self, Seat};

use super::super::super::window::format_uri_list;
use super::FileOperation;
use super::x11::{self, X11Error};

// ========================================================================
// Constants
// ========================================================================

/// The kind of a list of files, and that of their paths as text.
const FILE_LIST: &str = "text/uri-list";
const TEXT: &str = "text/plain;charset=utf-8";

/// How GNOME's file manager and its kin say it: the operation, and then the
/// addresses of the files, one a line.
const GNOME: &str = "x-special/gnome-copied-files";
const GNOME_COPY: &str = "copy";
const GNOME_CUT: &str = "cut";

/// How KDE's says it: a one beside the list of files that were cut.
const KDE: &str = "application/x-kde-cutselection";
const KDE_COPY: &str = "0";
const KDE_CUT: &str = "1";

/// The variable naming the Wayland compositor there is.
const WAYLAND_DISPLAY: &str = "WAYLAND_DISPLAY";

// ========================================================================
// Data Structures
// ========================================================================

/// Why files could not be offered with whether they were cut.
#[derive(Debug, Error)]
pub(super) enum OfferError {
    #[error("the compositor did not take them: {0}")]
    Wayland(#[from] copy::Error),
    #[error("the X server did not take them: {0}")]
    X11(#[from] X11Error),
}

// ========================================================================
// Functions
// ========================================================================

/// Puts `files` on the clipboard in every kind file managers read. The app
/// serves them until another takes the clipboard.
pub(super) fn offer(files: &[PathBuf], operation: FileOperation) -> Result<(), OfferError> {
    let kinds = kinds_of(files, operation);
    if env::var_os(WAYLAND_DISPLAY).is_some() {
        let sources = kinds.iter().map(|(kind, bytes)| MimeSource {
            mime_type: copy::MimeType::Specific((*kind).to_owned()),
            source: Source::Bytes(bytes.as_bytes().into()),
        });
        match copy::Options::new().copy_multi(sources.collect()) {
            Ok(()) => return Ok(()),
            // Not every compositor lets a window without the keyboard at its
            // clipboard; those have an X server that shares it.
            Err(error) if !x11::is_there() => return Err(error.into()),
            Err(error) => log::debug!("files go to the clipboard through X11: {error}"),
        }
    }
    x11::offer(kinds).map_err(OfferError::from)
}

/// What was done to the files on the clipboard, or `None` when nothing
/// there says.
pub(super) fn operation() -> Option<FileOperation> {
    [GNOME, KDE]
        .into_iter()
        .find_map(|kind| said_by(kind, &read(kind)?))
}

/// What is on the clipboard as `kind`.
fn read(kind: &str) -> Option<Vec<u8>> {
    if env::var_os(WAYLAND_DISPLAY).is_some() {
        let wanted = paste::MimeType::Specific(kind);
        match paste::get_contents(paste::ClipboardType::Regular, Seat::Unspecified, wanted) {
            Ok((mut pipe, _)) => {
                let mut bytes = Vec::new();
                pipe.read_to_end(&mut bytes).ok()?;
                return Some(bytes);
            }
            Err(paste::Error::ClipboardEmpty | paste::Error::NoMimeType) => return None,
            Err(error) => log::debug!("the clipboard is read through X11: {error}"),
        }
    }
    x11::read(kind)
        .inspect_err(|error| log::debug!("the clipboard was not read: {error}"))
        .ok()?
}

/// `files` as each kind says them, the text first: Wayland gives that for
/// the kinds of text it adds.
fn kinds_of(files: &[PathBuf], operation: FileOperation) -> Vec<(&'static str, String)> {
    // Another app has another folder that a relative path counts from.
    let whole = |file: &PathBuf| path::absolute(file).unwrap_or_else(|_| file.clone());
    let files: Vec<PathBuf> = files.iter().map(whole).collect();
    let paths: Vec<_> = files.iter().map(|file| file.to_string_lossy()).collect();
    let list = format_uri_list(&files);
    let addresses: Vec<&str> = list.lines().collect();
    let (gnome, kde) = match operation {
        FileOperation::Copy => (GNOME_COPY, KDE_COPY),
        FileOperation::Cut => (GNOME_CUT, KDE_CUT),
    };
    vec![
        (TEXT, paths.join("\n")),
        (GNOME, format!("{gnome}\n{}", addresses.join("\n"))),
        (KDE, kde.to_owned()),
        (FILE_LIST, list),
    ]
}

/// What `bytes`, given as `kind`, say was done to the files.
fn said_by(kind: &str, bytes: &[u8]) -> Option<FileOperation> {
    let text = String::from_utf8_lossy(bytes);
    let first = text.lines().next()?.trim_end_matches('\0').trim();
    let (copied, cut) = match kind == GNOME {
        true => (GNOME_COPY, GNOME_CUT),
        false => (KDE_COPY, KDE_CUT),
    };
    match first {
        first if first == cut => Some(FileOperation::Cut),
        first if first == copied => Some(FileOperation::Copy),
        _ => None,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_file_managers_are_told_of_a_cut_in_the_words_of_each() {
        let files = ["/tmp/a b".into(), "/tmp/c".into()];
        let kinds = kinds_of(&files, FileOperation::Cut);
        let given = |wanted| {
            let found = kinds.iter().find(|(kind, _)| *kind == wanted);
            found.map(|(_, text)| text.as_str())
        };
        assert_eq!(given(GNOME), Some("cut\nfile:///tmp/a%20b\nfile:///tmp/c"));
        assert_eq!(given(TEXT), Some("/tmp/a b\n/tmp/c"));
        for operation in [FileOperation::Copy, FileOperation::Cut] {
            for (kind, text) in kinds_of(&files, operation) {
                let told = said_by(kind, text.as_bytes());
                assert!([GNOME, KDE].contains(&kind) == told.is_some(), "{kind}");
                assert!(told.is_none_or(|told| told == operation), "{kind}");
            }
        }
        let here = kinds_of(&["here".into()], FileOperation::Copy);
        let folder = env::current_dir().expect("a folder");
        assert_eq!(here[0].1, folder.join("here").to_string_lossy());
        assert_eq!(said_by(KDE, b"1\0"), Some(FileOperation::Cut));
        assert_eq!(said_by(GNOME, b""), None);
    }
}
