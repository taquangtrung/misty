//! The label beside the pointer while something is dragged out of a window:
//! a window of its own that follows the pointer and takes nothing from it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

use super::super::{DragLabel, PhysicalPosition, PhysicalSize, SystemError};
use super::system::{self, Handle, Showing};

// ========================================================================
// Data Structures
// ========================================================================

/// The label of a drag, closed when dropped.
#[derive(Debug)]
pub(crate) struct DragIcon(pub(super) Arc<IconSurface>);

/// What the label shares with the event loop.
#[derive(Debug)]
pub(super) struct IconSurface {
    handle: Handle,
    is_over: AtomicBool,
    /// Where the part it shows is, from the pointer: its box alone, as
    /// Windows shows none of what is left see-through for a shadow.
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
}

// ========================================================================
// DragIcon Implementations
// ========================================================================

impl DragIcon {
    /// The part of the label it shows, from the pointer.
    pub(crate) fn area(&self) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
        (self.0.position, self.0.size)
    }

    /// Whether the drag has ended.
    pub(crate) fn is_over(&self) -> bool {
        self.0.is_over.load(Ordering::Relaxed)
    }

    /// Whether what was drawn on it stays, so it needs drawing only once.
    /// Here not when it was still hidden.
    pub(crate) fn keeps_picture(&self) -> bool {
        false
    }
}

impl HasDisplayHandle for DragIcon {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

impl HasWindowHandle for DragIcon {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.handle.lend()
    }
}

// ========================================================================
// IconSurface Implementations
// ========================================================================

impl IconSurface {
    /// Opens `label`, hidden until it is drawn and the drag begins.
    pub(super) fn open(label: &DragLabel) -> Result<Self, SystemError> {
        let icon = Self {
            handle: system::open_label()?,
            is_over: AtomicBool::new(false),
            position: label.box_position,
            size: label.box_size,
        };
        icon.follow_pointer();
        system::cut_corners(icon.handle, icon.size, label.corner_radius);
        Ok(icon)
    }

    /// Shows it.
    pub(super) fn show(&self) {
        system::show(self.handle, Showing::Inactive);
    }

    /// Puts it beside the pointer.
    pub(super) fn follow_pointer(&self) {
        let (x, y) = system::pointer_on_desktop();
        let position = PhysicalPosition::new(x + self.position.x, y + self.position.y);
        system::arrange_popup(self.handle, position, self.size);
    }

    /// Hides it, the drag having ended.
    pub(super) fn end(&self) {
        self.is_over.store(true, Ordering::Relaxed);
        system::show(self.handle, Showing::Hidden);
    }
}

impl Drop for IconSurface {
    fn drop(&mut self) {
        system::close(self.handle);
    }
}
