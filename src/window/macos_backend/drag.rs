//! Files and text dragged between a window and other apps. The pointer is
//! the drag's meanwhile, so its place comes with the drag.

use std::sync::Arc;

use objc2_foundation::NSPoint;

use super::super::{DragData, DragLabel, PointerButton, WindowEvent};
use super::drag_icon::IconSurface;
use super::event_loop::Client;
use super::window::Surface;
use super::{DragIcon, pasteboard};

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    // --------------------------------------------------------------------
    // Out of a window
    // --------------------------------------------------------------------

    /// Has the press held on `source` drag `data` to other apps, with
    /// `label` beside the pointer; nothing when none is held any more.
    pub(super) fn drag_out(
        &self,
        source: &Surface,
        data: &DragData,
        label: &DragLabel,
    ) -> Option<DragIcon> {
        let is_held = source.status().buttons.contains(&PointerButton::Left);
        let press = source.view().press().filter(|_| is_held)?;
        if !pasteboard::drag(source.view(), &press, data) {
            return None;
        }
        // From here on the pointer is the drag's.
        self.lose_pointer(source);
        source.status().pointer = None;
        self.add(source.handle, WindowEvent::PointerLeft);
        let icon = Arc::new(IconSurface::open(source, label));
        *self.drag_label.borrow_mut() = Some(Arc::clone(&icon));
        Some(DragIcon(icon))
    }

    /// Puts the label of the drag beside the pointer, now at `point` of the
    /// desktop.
    pub(super) fn move_drag_label(&self, point: NSPoint) {
        let label = self.drag_label.borrow().clone();
        if let Some(label) = label {
            label.follow_pointer(point);
        }
    }

    /// Notes that the drag out of a window ended.
    pub(super) fn end_drag(&self) {
        let label = self.drag_label.borrow_mut().take();
        if let Some(label) = label {
            label.end();
        }
    }

    // --------------------------------------------------------------------
    // Over a window
    // --------------------------------------------------------------------

    /// Follows `data` dragged into `surface` at `point` of the desktop.
    pub(super) fn follow_drag_in(&self, surface: &Surface, point: NSPoint, data: DragData) {
        self.follow_drag_over(surface, point);
        for event in data.hovered() {
            self.add(surface.handle, event);
        }
    }

    /// Follows a drag to `point` of the desktop, over `surface`.
    pub(super) fn follow_drag_over(&self, surface: &Surface, point: NSPoint) {
        let position = surface.position_of(point);
        self.add(surface.handle, WindowEvent::PointerMoved(position));
    }

    /// Notes that a drag left `surface`.
    pub(super) fn follow_drag_out(&self, surface: &Surface) {
        self.add(surface.handle, WindowEvent::FileHoverCancelled);
        self.add(surface.handle, WindowEvent::PointerLeft);
    }

    /// Hands `data` dropped at `point` of the desktop to `surface`.
    pub(super) fn follow_drop(&self, surface: &Surface, point: NSPoint, data: DragData) {
        self.follow_drag_over(surface, point);
        for event in data.dropped() {
            self.add(surface.handle, event);
        }
        // The pointer itself says where it is next.
        self.add(surface.handle, WindowEvent::PointerLeft);
    }
}
