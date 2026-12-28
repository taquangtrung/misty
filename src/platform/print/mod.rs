//! The system's own print dialog, shown for a PDF document: through the
//! desktop's portal on Linux and the BSDs, and by the system itself on
//! Windows and macOS.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod portal;
#[cfg(target_os = "windows")]
mod windows;

use thiserror::Error;

#[cfg(target_os = "macos")]
pub(crate) use macos::show;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) use portal::show;
#[cfg(target_os = "windows")]
pub(crate) use windows::show;

// ========================================================================
// Data Structures
// ========================================================================

/// A document to print.
pub(crate) struct PrintJob {
    /// The document, as PDF.
    pub(crate) bytes: Vec<u8>,
    /// What the printer's queue calls it.
    pub(crate) title: String,
}

/// How a [`PrintDialog`](crate::PrintDialog) ended.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Printed {
    /// The user closed the dialog without printing.
    Cancelled,
    /// The document went to the printer, or into the file the user chose.
    Sent,
}

/// Why a document could not be printed.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[non_exhaustive]
pub enum PrintError {
    /// The printer, or the system on its way there, refused the document:
    /// show the user why, and let them try again.
    #[error("the document could not be printed, check the printer and try again: {0}")]
    Failed(String),
    /// The system has no print dialog. On Linux it comes with the desktop's
    /// portal, of the package `xdg-desktop-portal-gtk` or
    /// `xdg-desktop-portal-kde`: offer to save the document instead.
    #[error(
        "the system has no print dialog, install the desktop's portal \
        (xdg-desktop-portal-gtk or -kde) or save the document instead: {0}"
    )]
    NoDialog(String),
}

/// What is called once the dialog is closed.
pub(crate) type PrintAnswer = Box<dyn FnOnce(Result<Printed, PrintError>) + Send>;
