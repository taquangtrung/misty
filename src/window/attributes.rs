//! What a window is opened with, and the plain values asked of or read from
//! the window system.

use std::error::Error;
use std::path::PathBuf;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use super::WindowEvent;
use super::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize, WindowId};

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
    /// The sizes the user may give it.
    pub(crate) limits: SizeLimits,
    /// Whether it fills the desktop.
    pub(crate) maximized: bool,
    /// The Option keys that act as Alt on macOS.
    pub(crate) option_as_alt: OptionAsAlt,
    /// The window it belongs to, above which it stays.
    pub(crate) parent: Option<Parent>,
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

/// The sizes the user may give a window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SizeLimits {
    /// The largest, or none.
    pub(crate) max: Option<LogicalSize<u32>>,
    /// The smallest, or none.
    pub(crate) min: Option<LogicalSize<u32>>,
    /// Whether the user may give it any other than it has.
    pub(crate) resizable: bool,
}

/// The window another belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Parent {
    /// Whether the other is to be answered before the parent is used again.
    /// The system is only told: what comes to the parent is not held back.
    pub(crate) is_blocked: bool,
    pub(crate) window: WindowId,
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
    /// Whether left and right are the other way around for `edge`, in a
    /// window read from right to left.
    pub(crate) from_right: bool,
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
    /// An image, as the bytes of a file of one: a PNG when it is misty's.
    Image(Vec<u8>),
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
// SizeLimits Implementations
// ========================================================================

impl SizeLimits {
    /// The size nearest to `size` within the limits, the smallest first
    /// where they contradict each other.
    pub(crate) fn hold(&self, size: LogicalSize<u32>) -> LogicalSize<u32> {
        let max = self.max.unwrap_or(LogicalSize::new(u32::MAX, u32::MAX));
        let min = self.min.unwrap_or(LogicalSize::new(1, 1));
        LogicalSize::new(
            size.width.min(max.width).max(min.width),
            size.height.min(max.height).max(min.height),
        )
    }

    /// The smallest and the largest size the user may give a window that is
    /// `size` large now.
    #[cfg(target_os = "linux")]
    pub(super) fn around(
        &self,
        size: LogicalSize<u32>,
    ) -> (Option<LogicalSize<u32>>, Option<LogicalSize<u32>>) {
        match self.resizable {
            true => (self.min, self.max),
            false => (Some(size), Some(size)),
        }
    }
}

// ========================================================================
// DragData Implementations
// ========================================================================

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
impl DragData {
    /// What a window is told of it dragged over the window.
    pub(super) fn hovered(self) -> Vec<WindowEvent> {
        match self {
            Self::Files(files) => files.into_iter().map(WindowEvent::FileHovered).collect(),
            Self::Image(_) => vec![WindowEvent::ImageHovered],
            Self::Text(_) => vec![WindowEvent::TextHovered],
        }
    }

    /// What a window is told of it dropped on the window.
    pub(super) fn dropped(self) -> Vec<WindowEvent> {
        match self {
            Self::Files(files) => files.into_iter().map(WindowEvent::FileDropped).collect(),
            Self::Image(bytes) => vec![WindowEvent::ImageDropped(bytes)],
            Self::Text(text) => vec![WindowEvent::TextDropped(text)],
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_size_is_held_within_the_limits_and_the_smallest_wins() {
        let limits = SizeLimits {
            max: Some(LogicalSize::new(300, 50)),
            min: Some(LogicalSize::new(100, 80)),
            resizable: true,
        };
        assert_eq!(
            limits.hold(LogicalSize::new(400, 10)),
            LogicalSize::new(300, 80)
        );
        let free = SizeLimits {
            max: None,
            min: None,
            resizable: false,
        };
        let size = LogicalSize::new(0, 40);
        assert_eq!(free.hold(size), LogicalSize::new(1, 40), "never nothing");
    }
}
