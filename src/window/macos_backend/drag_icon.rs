//! The label beside the pointer while something is dragged out of a window:
//! a window of its own that follows the pointer and takes nothing from it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2_app_kit::{NSEvent, NSPopUpMenuWindowLevel};
use objc2_foundation::{NSPoint, NSSize};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

use super::super::{DragLabel, PhysicalPosition, PhysicalSize};
use super::popup::open_bare;
use super::view::Part;
use super::window::{Native, Surface};

// ========================================================================
// Data Structures
// ========================================================================

/// The label of a drag, closed when dropped.
#[derive(Debug)]
pub(crate) struct DragIcon(pub(super) Arc<IconSurface>);

/// What the label shares with the event loop.
#[derive(Debug)]
pub(super) struct IconSurface {
    is_over: AtomicBool,
    native: Native,
    size: PhysicalSize<u32>,
}

// ========================================================================
// DragIcon Implementations
// ========================================================================

impl DragIcon {
    /// The part of the label it shows, from the pointer: all of it.
    pub(crate) fn area(&self) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
        (PhysicalPosition::new(0, 0), self.0.size)
    }

    /// Whether the drag has ended.
    pub(crate) fn is_over(&self) -> bool {
        self.0.is_over.load(Ordering::Relaxed)
    }

    /// Whether what was drawn on it stays, so it needs drawing only once.
    /// Nothing can be before the screen shows it.
    pub(crate) fn keeps_picture(&self) -> bool {
        false
    }
}

impl HasDisplayHandle for DragIcon {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}

impl HasWindowHandle for DragIcon {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.native.lend()
    }
}

// ========================================================================
// IconSurface Implementations
// ========================================================================

impl IconSurface {
    /// Shows `label`, dragged from `source`, beside the pointer, see-through
    /// until it is drawn.
    pub(super) fn open(source: &Surface, label: &DragLabel) -> Self {
        let scale_factor = source.status().scale_factor;
        let icon = Self {
            is_over: AtomicBool::new(false),
            native: open_bare(Part::Beside(source.handle)),
            size: label.size,
        };
        let points = |pixels: u32| f64::from(pixels) / scale_factor;
        let window = icon.native.window();
        window.setContentSize(NSSize::new(
            points(label.size.width),
            points(label.size.height),
        ));
        window.setIgnoresMouseEvents(true);
        window.setLevel(NSPopUpMenuWindowLevel);
        icon.follow_pointer(NSEvent::mouseLocation());
        window.orderFrontRegardless();
        icon
    }

    /// Puts it beside the pointer, now at `point` of the desktop.
    pub(super) fn follow_pointer(&self, point: NSPoint) {
        self.native.window().setFrameTopLeftPoint(point);
    }

    /// Hides it, the drag having ended.
    pub(super) fn end(&self) {
        self.is_over.store(true, Ordering::Relaxed);
        self.native.window().orderOut(None);
    }
}
