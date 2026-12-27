//! Files and text other apps drag over a window. The pointer is the drag's
//! meanwhile, so its place comes with the drag.

use super::super::{DragData, PhysicalPosition, WindowEvent};
use super::event_loop::Client;
use super::system::Handle;

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// Follows `data`, if misty takes it, dragged into `window` at `place`.
    pub(super) fn follow_drag_in(&self, window: Handle, place: (i32, i32), data: Option<DragData>) {
        let hovered = match data {
            Some(DragData::Files(files)) => {
                files.into_iter().map(WindowEvent::FileHovered).collect()
            }
            Some(DragData::Text(_)) => vec![WindowEvent::TextHovered],
            None => return,
        };
        self.follow_drag_over(window, place);
        for event in hovered {
            self.add(window, event);
        }
    }

    /// Follows a drag to `place` in `window`.
    pub(super) fn follow_drag_over(&self, window: Handle, (x, y): (i32, i32)) {
        let position = PhysicalPosition::new(f64::from(x), f64::from(y));
        self.add(window, WindowEvent::PointerMoved(position));
    }

    /// Notes that a drag left `window`.
    pub(super) fn follow_drag_out(&self, window: Handle) {
        self.add(window, WindowEvent::FileHoverCancelled);
        self.add(window, WindowEvent::PointerLeft);
    }

    /// Hands `data` dropped at `place` to `window`.
    pub(super) fn follow_drop(&self, window: Handle, place: (i32, i32), data: Option<DragData>) {
        let dropped = match data {
            Some(DragData::Files(files)) => {
                files.into_iter().map(WindowEvent::FileDropped).collect()
            }
            Some(DragData::Text(text)) => vec![WindowEvent::TextDropped(text)],
            None => return,
        };
        self.follow_drag_over(window, place);
        for event in dropped {
            self.add(window, event);
        }
        // The pointer itself says where it is next.
        self.add(window, WindowEvent::PointerLeft);
    }
}
