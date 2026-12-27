//! A popup on Windows: a window without a frame that belongs to another,
//! which it stays above, and never takes the keyboard from it.

use std::sync::{Arc, Mutex, PoisonError};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

use super::super::popup_place::Place;
use super::super::{PhysicalPosition, PhysicalSize, PopupAttributes, SystemError};
use super::system::{self, Handle, Showing};
use super::window::Surface;

// ========================================================================
// Data Structures
// ========================================================================

/// A popup open over a window, closed when dropped.
#[derive(Debug)]
pub(crate) struct PopupWindow(pub(super) Arc<PopupSurface>);

/// What a popup shares with the event loop.
#[derive(Debug)]
pub(super) struct PopupSurface {
    /// How round its corners are cut, as Windows shows none of what is left
    /// see-through there.
    corner_radius: f64,
    pub(super) handle: Handle,
    /// The window it belongs to, which gets its input.
    pub(super) owner: Handle,
    /// Where it is now.
    place: Mutex<Place>,
}

// ========================================================================
// PopupWindow Implementations
// ========================================================================

impl PopupWindow {
    /// Its size.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        self.0.place().size
    }

    /// Nothing: not every way to draw on Windows can leave a part of a
    /// window see-through for a shadow.
    pub(crate) fn margin(&self) -> u32 {
        0
    }

    /// The size of its window.
    pub(crate) fn surface_size(&self) -> PhysicalSize<u32> {
        self.inner_size()
    }

    /// Always: only its owner closes it.
    pub(crate) fn is_open(&self) -> bool {
        true
    }

    /// Where its top left corner is in the window it belongs to.
    pub(crate) fn position(&self) -> PhysicalPosition<i32> {
        self.0.place().position
    }

    /// Shows it, or leaves it as it is once it is shown.
    pub(crate) fn show(&self) {
        system::show(self.0.handle, Showing::Inactive);
    }
}

impl HasDisplayHandle for PopupWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

impl HasWindowHandle for PopupWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.handle.lend()
    }
}

// ========================================================================
// PopupSurface Implementations
// ========================================================================

impl PopupSurface {
    /// Opens a popup with `attributes` over `owner`, hidden.
    pub(super) fn open(owner: &Surface, attributes: &PopupAttributes) -> Result<Self, SystemError> {
        let popup = Self {
            corner_radius: attributes.corner_radius,
            handle: system::open_popup(owner.handle)?,
            owner: owner.handle,
            place: Mutex::new(place_beside(owner, attributes)),
        };
        system::allow_fingers(popup.handle);
        popup.set_place(popup.place());
        Ok(popup)
    }

    /// Where it is now.
    pub(super) fn place(&self) -> Place {
        *self.place.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves it along with its window, whose content is now at `position`.
    pub(super) fn follow(&self, position: PhysicalPosition<i32>) {
        let before = self.place();
        if before.window_position != position {
            self.set_place(Place {
                window_position: position,
                ..before
            });
        }
    }

    /// Moves and sizes it as `attributes` over `owner` now say.
    pub(super) fn move_to(&self, owner: &Surface, attributes: &PopupAttributes) {
        self.set_place(place_beside(owner, attributes));
    }

    /// Puts it at `place`.
    fn set_place(&self, place: Place) {
        *self.place.lock().unwrap_or_else(PoisonError::into_inner) = place;
        let (x, y) = place.on_the_desktop();
        system::arrange_popup(self.handle, PhysicalPosition::new(x, y), place.size);
        system::cut_corners(self.handle, place.size, self.corner_radius);
    }
}

impl Drop for PopupSurface {
    fn drop(&mut self) {
        system::close(self.handle);
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Where a popup with `attributes` over `owner` goes, off the task bar.
fn place_beside(owner: &Surface, attributes: &PopupAttributes) -> Place {
    let position = system::content_position(owner.handle);
    let placed = Place::beside(position, attributes, |anchor| {
        Ok::<_, std::convert::Infallible>(system::room_around(anchor))
    });
    match placed {
        Ok(place) => place,
    }
}
