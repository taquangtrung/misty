//! [`SystemClipboard`]: the operating system's clipboard as text, as HTML
//! with plain text for apps that paste only that, as an image, or as a list
//! of files, and on X11 and Wayland the primary selection (selected text, pasted with
//! the middle button) beside it.
//!
//! Files go as the platform's file list (`text/uri-list` on X11 and
//! Wayland, `CF_HDROP` on Windows, file URLs on macOS), which file
//! managers paste. Whether they were cut or copied goes along on Linux, in
//! the words of GNOME's file manager and of KDE's, and on Windows; macOS has
//! no word for it, so there a cut stays one only inside the app. Text holding `file://` URIs, one a line, also reads as files.
//!
//! Every text written is also kept in the process, so copy and paste
//! inside the app keep working when the system cannot be reached: no
//! clipboard at all (a headless session), a selection the platform lacks
//! (the primary selection on Windows and macOS), or a transfer that failed.
//! Reading prefers the system, so text copied in other apps arrives.
//!
//! On X11 and Wayland the app itself serves what it copied until another
//! app takes the clipboard, so keep one `SystemClipboard` for the app's
//! whole life; what was copied is lost when it is dropped unless a
//! clipboard manager took a copy.
//!
//! The window runtime keeps that one clipboard and lends it to every
//! callback, through [`AppContext::clipboard`](crate::AppContext::clipboard)
//! and [`EventCx::clipboard`](crate::EventCx::clipboard).

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

use std::fmt;
use std::path::PathBuf;

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))
))]
use arboard::{GetExtLinux, LinuxClipboardKind, SetExtLinux};
use thiserror::Error;

use super::super::window::{IconPixels, parse_uri_list};

// ========================================================================
// Constants
// ========================================================================

/// The most copies [`SystemClipboard::take_copied`] holds for the app
/// before it asks; older ones are forgotten.
const MAX_COPIED: usize = 32;

/// Whether the platform has a primary selection (X11 and Wayland), which
/// text fields write a selection to and paste on a middle click.
pub(crate) const HAS_PRIMARY_SELECTION: bool = cfg!(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "android",
        target_os = "emscripten"
    ))
));

// ========================================================================
// Data Structures
// ========================================================================

/// The system clipboard and primary selection, with an in-process copy of
/// what the app wrote to each.
pub struct SystemClipboard {
    /// The system's clipboard, or `None` when it could not be opened.
    backend: Option<Box<dyn ClipboardBackend>>,
    /// The text last written to the clipboard, kept in the process.
    clipboard: Option<String>,
    /// The texts written to the clipboard since the app last asked, the
    /// oldest first.
    copied: Vec<String>,
    /// The files last written to the clipboard and how, kept in the
    /// process.
    files: Option<(Vec<PathBuf>, FileOperation)>,
    /// The image last written to the clipboard, kept in the process.
    image: Option<IconPixels>,
    /// The text last written to the primary selection, kept in the
    /// process.
    primary: Option<String>,
}

/// Which of the system's clipboards.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ClipboardKind {
    /// The clipboard of explicit copy and paste.
    Clipboard,
    /// The primary selection of X11 and Wayland: the text last selected,
    /// pasted with the middle button. Kept in the process only where the
    /// platform has none.
    Primary,
}

/// Whether files on the clipboard were copied or cut, so a paste copies
/// or moves them.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FileOperation {
    /// Copied: a paste copies them.
    Copy,
    /// Cut: a paste moves them.
    Cut,
}

/// Why what was written to a [`SystemClipboard`] stayed in the process.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ClipboardError {
    /// The system refused it; the reason is for people to read.
    #[error("the system clipboard refused what was copied: {0}")]
    Refused(String),
    /// The platform has no such clipboard, such as the primary selection
    /// outside X11 and Wayland.
    #[error("the system has no such clipboard")]
    Unsupported,
    /// No system clipboard could be opened when the app started.
    #[error("no system clipboard is available")]
    Unavailable,
}

/// The arboard clipboard, the one real [`ClipboardBackend`].
struct ArboardBackend {
    clipboard: arboard::Clipboard,
    /// Whether the files last written went out with whether they were cut,
    /// so that files that do not say come from another app, which copied
    /// them.
    says_cut: bool,
}

// ========================================================================
// Traits
// ========================================================================

/// Where text goes to reach other apps: the system, or a fake in tests.
trait ClipboardBackend: Send {
    /// The text on `kind`.
    fn get(&mut self, kind: ClipboardKind) -> Result<String, arboard::Error>;

    /// Puts `text` on `kind`.
    fn set(&mut self, kind: ClipboardKind, text: &str) -> Result<(), arboard::Error>;

    /// The files on the clipboard.
    fn get_files(&mut self) -> Result<Vec<PathBuf>, arboard::Error>;

    /// Puts `files` on the clipboard, copied or cut.
    fn set_files(
        &mut self,
        files: &[PathBuf],
        operation: FileOperation,
    ) -> Result<(), arboard::Error>;

    /// Whether the files on the clipboard were copied or cut, or `None`
    /// where that is not known.
    fn operation(&mut self) -> Option<FileOperation>;

    /// The image on the clipboard.
    fn get_image(&mut self) -> Result<IconPixels, arboard::Error>;

    /// Puts `image` on the clipboard.
    fn set_image(&mut self, image: &IconPixels) -> Result<(), arboard::Error>;

    /// Puts `html` on the clipboard, with `text` for apps that paste only
    /// plain text.
    fn set_html(&mut self, html: &str, text: &str) -> Result<(), arboard::Error>;
}

// ========================================================================
// SystemClipboard Implementations
// ========================================================================

impl SystemClipboard {
    /// The system clipboard, or the in-process copy alone when the system
    /// has none to open (no display, no clipboard service).
    pub fn new() -> Self {
        let backend = arboard::Clipboard::new()
            .ok()
            .map(|clipboard| Box::new(ArboardBackend::new(clipboard)) as Box<dyn ClipboardBackend>);
        Self::with_backend(backend)
    }

    /// The texts written to the clipboard (not the primary selection) since
    /// the last call, the oldest first: what a text field copied, cut, or
    /// copied from its region, for an app that keeps a clipboard history.
    pub fn take_copied(&mut self) -> Vec<String> {
        std::mem::take(&mut self.copied)
    }

    /// Whether the system clipboard was opened, rather than only the
    /// in-process copy.
    pub fn is_system(&self) -> bool {
        self.backend.is_some()
    }

    /// The text on `kind`: what the system holds, `None` when it holds no
    /// text, or what the app last wrote when the system cannot be read.
    pub fn read_text(&mut self, kind: ClipboardKind) -> Option<String> {
        let read = self.backend.as_mut().map(|backend| backend.get(kind));
        match read {
            Some(Ok(text)) => Some(text),
            Some(Err(arboard::Error::ContentNotAvailable)) => None,
            Some(Err(_)) | None => self.slot(kind).clone(),
        }
    }

    /// Puts `text` on `kind`, keeping it in the process too, so the app
    /// reads it back even when the system refused it, as the error says.
    pub fn write_text(&mut self, kind: ClipboardKind, text: &str) -> Result<(), ClipboardError> {
        if kind == ClipboardKind::Clipboard {
            self.forget_copies();
            self.note_copied(text);
        }
        *self.slot(kind) = Some(text.to_owned());
        let Some(backend) = self.backend.as_mut() else {
            return Err(ClipboardError::Unavailable);
        };
        backend.set(kind, text).map_err(write_error)
    }

    /// Puts `html` on the clipboard, with `text` for apps that paste only
    /// plain text, keeping `text` in the process too, so the app reads it
    /// back even when the system refused it, as the error says.
    pub fn write_html(&mut self, html: &str, text: &str) -> Result<(), ClipboardError> {
        self.forget_copies();
        self.clipboard = Some(text.to_owned());
        self.note_copied(text);
        let Some(backend) = self.backend.as_mut() else {
            return Err(ClipboardError::Unavailable);
        };
        backend.set_html(html, text).map_err(write_error)
    }

    /// Puts `files` on the clipboard, copied or cut as `operation` says,
    /// keeping them in the process too, so the app reads them back (cut or
    /// copied) even when the system refused them, as the error says.
    pub fn set_files(
        &mut self,
        files: &[PathBuf],
        operation: FileOperation,
    ) -> Result<(), ClipboardError> {
        self.forget_copies();
        self.files = Some((files.to_vec(), operation));
        let Some(backend) = self.backend.as_mut() else {
            return Err(ClipboardError::Unavailable);
        };
        backend.set_files(files, operation).map_err(write_error)
    }

    /// The files on the clipboard and whether they were cut: the system's
    /// file list (on macOS, cut when it is the list this app cut last), else files
    /// named by `file://` URIs in its text; what the app last wrote when
    /// the system cannot be read; `None` when it holds no files.
    pub fn files(&mut self) -> Option<(Vec<PathBuf>, FileOperation)> {
        let read = self.backend.as_mut().map(|backend| backend.get_files());
        let files = match read {
            Some(Ok(files)) if !files.is_empty() => files,
            Some(Ok(_) | Err(arboard::Error::ContentNotAvailable)) => {
                let text = self.read_text(ClipboardKind::Clipboard)?;
                let files = parse_uri_list(&text);
                if files.is_empty() {
                    return None;
                }
                files
            }
            Some(Err(_)) | None => return self.files.clone(),
        };
        let told = self
            .backend
            .as_mut()
            .and_then(|backend| backend.operation());
        let operation = told.unwrap_or_else(|| match &self.files {
            Some((own, operation)) if are_same(own, &files) => *operation,
            Some(_) | None => FileOperation::Copy,
        });
        Some((files, operation))
    }

    /// The pixels of the image on the clipboard; what the app last wrote
    /// when the system cannot be read.
    pub(crate) fn read_pixels(&mut self) -> Option<IconPixels> {
        match self.backend.as_mut().map(|backend| backend.get_image()) {
            Some(Ok(image)) => Some(image),
            Some(Err(arboard::Error::ContentNotAvailable)) => None,
            Some(Err(_)) | None => self.image.clone(),
        }
    }

    /// Puts an image of `pixels` on the clipboard, keeping it in the process
    /// too.
    pub(crate) fn write_pixels(&mut self, pixels: IconPixels) -> Result<(), ClipboardError> {
        self.forget_copies();
        let pixels = self.image.insert(pixels);
        let Some(backend) = self.backend.as_mut() else {
            return Err(ClipboardError::Unavailable);
        };
        backend.set_image(pixels).map_err(write_error)
    }

    /// A clipboard that never reaches the system, for tests.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn in_process() -> Self {
        Self::with_backend(None)
    }

    /// A clipboard over `backend`, or in-process only when `None`.
    fn with_backend(backend: Option<Box<dyn ClipboardBackend>>) -> Self {
        Self {
            backend,
            clipboard: None,
            copied: Vec::new(),
            files: None,
            image: None,
            primary: None,
        }
    }

    /// Lets go of what the process kept of the clipboard, which holds one
    /// thing at a time.
    fn forget_copies(&mut self) {
        self.clipboard = None;
        self.files = None;
        self.image = None;
    }

    /// Keeps `text`, just written to the clipboard, for
    /// [`SystemClipboard::take_copied`].
    fn note_copied(&mut self, text: &str) {
        if self.copied.len() == MAX_COPIED {
            self.copied.remove(0);
        }
        self.copied.push(text.to_owned());
    }

    /// The in-process copy of `kind`.
    fn slot(&mut self, kind: ClipboardKind) -> &mut Option<String> {
        match kind {
            ClipboardKind::Clipboard => &mut self.clipboard,
            ClipboardKind::Primary => &mut self.primary,
        }
    }
}

impl Default for SystemClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for SystemClipboard {
    /// Says whether the system's clipboard is open, never what it holds.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemClipboard")
            .field("is_system", &self.is_system())
            .finish_non_exhaustive()
    }
}

// ========================================================================
// ArboardBackend Implementations
// ========================================================================

impl ArboardBackend {
    fn new(clipboard: arboard::Clipboard) -> Self {
        Self {
            clipboard,
            says_cut: false,
        }
    }

    /// Puts `files` on the clipboard, with `operation` where other apps
    /// read it.
    #[cfg(target_os = "linux")]
    fn write_files(
        &mut self,
        files: &[PathBuf],
        operation: FileOperation,
    ) -> Result<(), arboard::Error> {
        let offered = linux::offer(files, operation);
        self.says_cut = offered.is_ok();
        offered.or_else(|error| {
            log::warn!("files on the clipboard do not say whether they were cut: {error}");
            self.clipboard.set().file_list(files)
        })
    }

    #[cfg(target_os = "windows")]
    fn write_files(
        &mut self,
        files: &[PathBuf],
        operation: FileOperation,
    ) -> Result<(), arboard::Error> {
        // Files are put beside what is there, unlike text and images, so an
        // image copied before them would still be pasted.
        self.clipboard.clear()?;
        self.clipboard.set().file_list(files)?;
        let said = windows::say(operation);
        self.says_cut = said.is_ok();
        if let Err(error) = said {
            log::warn!("files on the clipboard do not say whether they were cut: {error}");
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    fn write_files(
        &mut self,
        files: &[PathBuf],
        _operation: FileOperation,
    ) -> Result<(), arboard::Error> {
        self.clipboard.set().file_list(files)
    }

    /// Whether the files on the clipboard were copied or cut, where that is
    /// known.
    fn read_operation(&self) -> Option<FileOperation> {
        #[cfg(target_os = "linux")]
        let told = linux::operation();
        #[cfg(target_os = "windows")]
        let told = windows::operation();
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        let told = None;
        told.or_else(|| self.says_cut.then_some(FileOperation::Copy))
    }
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))
))]
impl ClipboardBackend for ArboardBackend {
    fn get(&mut self, kind: ClipboardKind) -> Result<String, arboard::Error> {
        self.clipboard.get().clipboard(linux_kind(kind)).text()
    }

    fn set(&mut self, kind: ClipboardKind, text: &str) -> Result<(), arboard::Error> {
        self.clipboard.set().clipboard(linux_kind(kind)).text(text)
    }

    fn get_files(&mut self) -> Result<Vec<PathBuf>, arboard::Error> {
        self.clipboard.get().file_list()
    }

    fn set_files(
        &mut self,
        files: &[PathBuf],
        operation: FileOperation,
    ) -> Result<(), arboard::Error> {
        self.write_files(files, operation)
    }

    fn operation(&mut self) -> Option<FileOperation> {
        self.read_operation()
    }

    fn get_image(&mut self) -> Result<IconPixels, arboard::Error> {
        self.clipboard.get_image().map(pixels_of)
    }

    fn set_image(&mut self, image: &IconPixels) -> Result<(), arboard::Error> {
        self.clipboard.set_image(image_of(image))
    }

    fn set_html(&mut self, html: &str, text: &str) -> Result<(), arboard::Error> {
        self.clipboard.set_html(html, Some(text))
    }
}

#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))
)))]
impl ClipboardBackend for ArboardBackend {
    fn get(&mut self, kind: ClipboardKind) -> Result<String, arboard::Error> {
        match kind {
            ClipboardKind::Clipboard => self.clipboard.get_text(),
            ClipboardKind::Primary => Err(arboard::Error::ClipboardNotSupported),
        }
    }

    fn set(&mut self, kind: ClipboardKind, text: &str) -> Result<(), arboard::Error> {
        match kind {
            ClipboardKind::Clipboard => self.clipboard.set_text(text),
            ClipboardKind::Primary => Err(arboard::Error::ClipboardNotSupported),
        }
    }

    fn get_files(&mut self) -> Result<Vec<PathBuf>, arboard::Error> {
        self.clipboard.get().file_list()
    }

    fn set_files(
        &mut self,
        files: &[PathBuf],
        operation: FileOperation,
    ) -> Result<(), arboard::Error> {
        self.write_files(files, operation)
    }

    fn operation(&mut self) -> Option<FileOperation> {
        self.read_operation()
    }

    fn get_image(&mut self) -> Result<IconPixels, arboard::Error> {
        self.clipboard.get_image().map(pixels_of)
    }

    fn set_image(&mut self, image: &IconPixels) -> Result<(), arboard::Error> {
        self.clipboard.set_image(image_of(image))
    }

    fn set_html(&mut self, html: &str, text: &str) -> Result<(), arboard::Error> {
        self.clipboard.set_html(html, Some(text))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The [`ClipboardError`] for arboard's refusal to write: unsupported
/// when the clipboard kind does not exist here, else refused, saying why.
fn write_error(error: arboard::Error) -> ClipboardError {
    match error {
        arboard::Error::ClipboardNotSupported => ClipboardError::Unsupported,
        error => ClipboardError::Refused(error.to_string()),
    }
}

/// Whether both lists name the same files: a system may give back the path
/// of one with its links followed.
fn are_same(own: &[PathBuf], given: &[PathBuf]) -> bool {
    let whole = |file: &PathBuf| file.canonicalize().unwrap_or_else(|_| file.clone());
    own.len() == given.len()
        && own
            .iter()
            .zip(given)
            .all(|(own, given)| own == given || whole(own) == whole(given))
}

/// An image of arboard's as misty keeps one.
fn pixels_of(image: arboard::ImageData<'_>) -> IconPixels {
    IconPixels {
        height: image.height as u32,
        rgba: image.bytes.into_owned(),
        width: image.width as u32,
    }
}

/// `image` as arboard takes it.
fn image_of(image: &IconPixels) -> arboard::ImageData<'_> {
    arboard::ImageData {
        bytes: image.rgba.as_slice().into(),
        height: image.height as usize,
        width: image.width as usize,
    }
}

/// The X11 and Wayland selection `kind` names.
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))
))]
fn linux_kind(kind: ClipboardKind) -> LinuxClipboardKind {
    match kind {
        ClipboardKind::Clipboard => LinuxClipboardKind::Clipboard,
        ClipboardKind::Primary => LinuxClipboardKind::Primary,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// A system clipboard holding text per kind, refusing kinds listed in
    /// `unsupported`.
    #[derive(Default)]
    struct FakeBackend {
        files: Option<Vec<PathBuf>>,
        held: HashMap<ClipboardKind, String>,
        html: Option<String>,
        image: Option<IconPixels>,
        operation: Option<FileOperation>,
        unsupported: Vec<ClipboardKind>,
    }

    impl ClipboardBackend for FakeBackend {
        fn get(&mut self, kind: ClipboardKind) -> Result<String, arboard::Error> {
            if self.unsupported.contains(&kind) {
                return Err(arboard::Error::ClipboardNotSupported);
            }
            self.held
                .get(&kind)
                .cloned()
                .ok_or(arboard::Error::ContentNotAvailable)
        }

        fn set(&mut self, kind: ClipboardKind, text: &str) -> Result<(), arboard::Error> {
            if self.unsupported.contains(&kind) {
                return Err(arboard::Error::ClipboardNotSupported);
            }
            self.held.insert(kind, text.to_owned());
            Ok(())
        }

        fn get_files(&mut self) -> Result<Vec<PathBuf>, arboard::Error> {
            match &self.files {
                Some(files) => Ok(files.clone()),
                None => Err(arboard::Error::ContentNotAvailable),
            }
        }

        fn set_files(
            &mut self,
            files: &[PathBuf],
            _operation: FileOperation,
        ) -> Result<(), arboard::Error> {
            self.files = Some(files.to_vec());
            Ok(())
        }

        fn operation(&mut self) -> Option<FileOperation> {
            self.operation
        }

        fn get_image(&mut self) -> Result<IconPixels, arboard::Error> {
            self.image
                .clone()
                .ok_or(arboard::Error::ContentNotAvailable)
        }

        fn set_image(&mut self, image: &IconPixels) -> Result<(), arboard::Error> {
            self.image = Some(image.clone());
            Ok(())
        }

        fn set_html(&mut self, html: &str, text: &str) -> Result<(), arboard::Error> {
            self.html = Some(html.to_owned());
            self.held.insert(ClipboardKind::Clipboard, text.to_owned());
            Ok(())
        }
    }

    fn with_fake(fake: FakeBackend) -> SystemClipboard {
        SystemClipboard::with_backend(Some(Box::new(fake)))
    }

    #[test]
    fn test_reads_prefer_the_system_so_text_from_other_apps_arrives() {
        let mut held = HashMap::new();
        held.insert(ClipboardKind::Clipboard, "from another app".to_owned());
        let mut clipboard = with_fake(FakeBackend {
            held,
            ..FakeBackend::default()
        });
        assert_eq!(
            clipboard.read_text(ClipboardKind::Clipboard).as_deref(),
            Some("from another app")
        );
        assert_eq!(clipboard.read_text(ClipboardKind::Primary), None);
    }

    #[test]
    fn test_an_unsupported_selection_keeps_its_text_in_the_process() {
        let mut clipboard = with_fake(FakeBackend {
            unsupported: vec![ClipboardKind::Primary],
            ..FakeBackend::default()
        });
        let written = clipboard.write_text(ClipboardKind::Primary, "selected");
        assert!(matches!(written, Err(ClipboardError::Unsupported)));
        assert_eq!(
            clipboard.read_text(ClipboardKind::Primary).as_deref(),
            Some("selected")
        );
        assert!(
            clipboard
                .write_text(ClipboardKind::Clipboard, "copied")
                .is_ok()
        );
        assert_eq!(
            clipboard.read_text(ClipboardKind::Clipboard).as_deref(),
            Some("copied")
        );
    }

    #[test]
    fn test_without_a_system_clipboard_copy_and_paste_stay_in_the_process() {
        let mut clipboard = SystemClipboard::with_backend(None);
        assert!(!clipboard.is_system());
        assert_eq!(clipboard.read_text(ClipboardKind::Clipboard), None);
        let written = clipboard.write_text(ClipboardKind::Clipboard, "kept");
        assert!(matches!(written, Err(ClipboardError::Unavailable)));
        assert_eq!(
            clipboard.read_text(ClipboardKind::Clipboard).as_deref(),
            Some("kept")
        );
        assert_eq!(clipboard.read_text(ClipboardKind::Primary), None);
    }

    #[test]
    fn test_html_pastes_as_its_text_in_apps_that_take_only_text() {
        let mut clipboard = with_fake(FakeBackend::default());
        assert!(clipboard.write_html("<b>bold</b>", "bold").is_ok());
        assert_eq!(
            clipboard.read_text(ClipboardKind::Clipboard).as_deref(),
            Some("bold")
        );
        let mut offline = SystemClipboard::with_backend(None);
        let written = offline.write_html("<b>kept</b>", "kept");
        assert!(matches!(written, Err(ClipboardError::Unavailable)));
        assert_eq!(
            offline.read_text(ClipboardKind::Clipboard).as_deref(),
            Some("kept")
        );
    }

    #[test]
    fn test_files_round_trip_in_process_and_a_cut_stays_a_cut_only_for_its_own_list() {
        let files = vec![PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/ü")];
        let mut alone = SystemClipboard::in_process();
        assert!(
            alone.set_files(&files, FileOperation::Cut).is_err(),
            "no system"
        );
        assert_eq!(alone.files(), Some((files.clone(), FileOperation::Cut)));
        let mut clipboard = with_fake(FakeBackend::default());
        clipboard
            .set_files(&files, FileOperation::Cut)
            .expect("the fake takes files");
        assert_eq!(clipboard.files(), Some((files.clone(), FileOperation::Cut)));
        let mut other = with_fake(FakeBackend {
            files: Some(vec![PathBuf::from("/elsewhere")]),
            ..FakeBackend::default()
        });
        other.files = Some((files.clone(), FileOperation::Cut));
        assert_eq!(
            other.files(),
            Some((vec![PathBuf::from("/elsewhere")], FileOperation::Copy)),
            "another app's files arrive copied"
        );
        // The same list, which another app copied since.
        clipboard.backend = Some(Box::new(FakeBackend {
            files: Some(files.clone()),
            operation: Some(FileOperation::Copy),
            ..FakeBackend::default()
        }));
        assert_eq!(clipboard.files(), Some((files, FileOperation::Copy)));
    }

    #[test]
    fn test_a_cut_stays_one_when_the_system_gives_the_path_another_way() {
        let folder = std::env::current_dir().expect("a folder");
        let (cut, given) = (folder.join("src/../Cargo.toml"), folder.join("Cargo.toml"));
        let mut clipboard = with_fake(FakeBackend::default());
        clipboard
            .set_files(&[cut], FileOperation::Cut)
            .expect("the fake takes files");
        clipboard.backend = Some(Box::new(FakeBackend {
            files: Some(vec![given.clone()]),
            ..FakeBackend::default()
        }));
        assert_eq!(clipboard.files(), Some((vec![given], FileOperation::Cut)));
    }

    #[test]
    fn test_text_of_file_uris_reads_as_files_and_other_text_as_none() {
        let mut held = HashMap::new();
        held.insert(ClipboardKind::Clipboard, "file:///tmp/x.txt\n".to_owned());
        let mut clipboard = with_fake(FakeBackend {
            held,
            ..FakeBackend::default()
        });
        assert_eq!(
            clipboard.files(),
            Some((vec![PathBuf::from("/tmp/x.txt")], FileOperation::Copy))
        );
        clipboard
            .write_text(ClipboardKind::Clipboard, "just words")
            .expect("the fake takes text");
        assert_eq!(clipboard.files(), None);
    }
}
