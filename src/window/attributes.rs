//! What a window is opened with, and the plain values asked of or read from
//! the window system.

use std::error::Error;
use std::path::PathBuf;

#[cfg(any(target_os = "macos", target_os = "windows"))]
use super::WindowEvent;
use super::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};

// ========================================================================
// Data Structures
// ========================================================================

/// The window system's own error, its type the backend's business.
pub(crate) type SystemError = Box<dyn Error + Send + Sync>;

/// What to open a window with. It always opens hidden.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WindowAttributes {
    /// Whether it takes the keyboard as it is first shown.
    pub(crate) active: bool,
    /// Whether it stays above other windows.
    pub(crate) always_on_top: bool,
    /// The app's id, by which a Linux desktop finds its entry.
    pub(crate) app_id: Option<String>,
    /// Whether the system draws its frame.
    pub(crate) decorations: bool,
    /// Its picture, or the system's default.
    pub(crate) icon: Option<IconPixels>,
    /// Whether it fills the desktop.
    pub(crate) maximized: bool,
    /// The smallest the user may make it.
    pub(crate) min_size: Option<LogicalSize<u32>>,
    /// The Option keys that act as Alt on macOS.
    pub(crate) option_as_alt: OptionAsAlt,
    /// Where on the desktop, or left to the system.
    pub(crate) position: Option<LogicalPosition<i32>>,
    /// Whether the system is to round its corners when it draws no frame.
    pub(crate) rounded: bool,
    /// Its size without the frame.
    pub(crate) size: LogicalSize<u32>,
    /// Whether the task bar lists it.
    pub(crate) taskbar: bool,
    /// Its title.
    pub(crate) title: String,
    /// Whether what is left transparent shows the desktop.
    pub(crate) transparent: bool,
}

/// What to open a popup with, in the pixels of the window it belongs to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PopupAttributes {
    /// The top left corner of what it opens beside.
    pub(crate) anchor_position: PhysicalPosition<f64>,
    /// The size of what it opens beside.
    pub(crate) anchor_size: PhysicalSize<f64>,
    /// How round its corners are drawn.
    pub(crate) corner_radius: f64,
    /// The edge of that it opens at, or at the opposite one when only there
    /// the display has room.
    pub(crate) edge: PopupEdge,
    /// The room its shadow takes on every side of it, past its size.
    pub(crate) margin: f64,
    /// The size it would have, given less where the display is smaller.
    pub(crate) size: PhysicalSize<f64>,
}

/// What a drag gives the app it is dropped on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DragData {
    /// Files, which the app copies.
    Files(Vec<PathBuf>),
    Text(String),
}

/// The label that follows the pointer during a drag between apps, measured
/// from the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DragLabel {
    /// Where its box starts.
    pub(crate) box_position: PhysicalPosition<i32>,
    pub(crate) box_size: PhysicalSize<u32>,
    /// How round the corners of its box are drawn.
    pub(crate) corner_radius: f64,
    /// How far it goes, its box and its shadow.
    pub(crate) size: PhysicalSize<u32>,
}

/// The edge of its anchor a popup opens at.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PopupEdge {
    /// Over it, left edges aligned.
    Above,
    /// Under it, left edges aligned.
    Below,
    /// Beside it, top edges aligned.
    Right,
}

/// A picture for a window: four bytes, red, green, blue, and alpha, per
/// pixel.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IconPixels {
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u32,
}

/// One display of the desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Monitor {
    /// Its top left corner on the desktop.
    pub(crate) position: PhysicalPosition<i32>,
    /// Its physical pixels per logical pixel.
    pub(crate) scale_factor: f64,
    /// Its size.
    pub(crate) size: PhysicalSize<u32>,
}

/// The user's choice of light or dark windows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ColorScheme {
    Dark,
    Light,
}

/// The Option keys that act as Alt rather than type characters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OptionAsAlt {
    Both,
    Left,
    None,
    Right,
}

/// The edge or corner a window is resized from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResizeDirection {
    East,
    North,
    NorthEast,
    NorthWest,
    South,
    SouthEast,
    SouthWest,
    West,
}

// ========================================================================
// DragData Implementations
// ========================================================================

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl DragData {
    /// What a window is told of it dragged over the window.
    pub(super) fn hovered(self) -> Vec<WindowEvent> {
        match self {
            Self::Files(files) => files.into_iter().map(WindowEvent::FileHovered).collect(),
            Self::Text(_) => vec![WindowEvent::TextHovered],
        }
    }

    /// What a window is told of it dropped on the window.
    pub(super) fn dropped(self) -> Vec<WindowEvent> {
        match self {
            Self::Files(files) => files.into_iter().map(WindowEvent::FileDropped).collect(),
            Self::Text(text) => vec![WindowEvent::TextDropped(text)],
        }
    }
}
