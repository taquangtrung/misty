//! Files and text dragged between a window and other apps. The pointer is
//! the drag's meanwhile, so its place comes with the drag.

use std::sync::Arc;

use super::super::{DragData, DragLabel, PhysicalPosition, PointerButton, WindowEvent};
use super::DragIcon;
use super::drag_icon::IconSurface;
use super::event_loop::Client;
use super::system::{self, Handle};
use super::window::Surface;

// ========================================================================
// Data Structures
// ========================================================================

/// A drag out of a window that begins with the end of the turn, as Windows
/// keeps the thread until it is over.
pub(super) struct DragOut {
    data: DragData,
    /// The label beside the pointer.
    icon: Option<Arc<IconSurface>>,
    /// The window it comes from.
    source: Handle,
}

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
        if !source.status().buttons.contains(&PointerButton::Left) {
            return None;
        }
        // From here on the pointer is the drag's: letting go of it tells the
        // window that the button is up.
        system::release_pointer();
        source.status().pointer = None;
        self.add(source.handle, WindowEvent::PointerLeft);
        let icon = IconSurface::open(label)
            .inspect_err(|error| log::warn!("a drag has no label: {error}"))
            .ok()
            .map(Arc::new);
        *self.drag_out.borrow_mut() = Some(DragOut {
            data: data.clone(),
            icon: icon.clone(),
            source: source.handle,
        });
        icon.map(DragIcon)
    }

    /// Runs the drag a turn asked for, if it did, until it is over.
    pub(super) fn run_drag_out(&self) {
        let asked = self.drag_out.borrow_mut().take();
        let Some(DragOut { data, icon, source }) = asked else {
            return;
        };
        if system::is_left_button_down() {
            if let Some(icon) = &icon {
                icon.show();
                // What was drawn while it was hidden may be lost.
                if let Some(source) = self.surface(source) {
                    source.status().redraw = true;
                    self.wake();
                }
            }
            let label = icon.clone();
            system::drag_to_apps(&data, move || {
                if let Some(label) = &label {
                    label.follow_pointer();
                }
            });
        }
        if let Some(icon) = &icon {
            icon.end();
        }
    }

    // --------------------------------------------------------------------
    // Over a window
    // --------------------------------------------------------------------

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
