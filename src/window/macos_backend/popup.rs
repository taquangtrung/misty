//! A popup on macOS: a window without a frame that belongs to another, with
//! which it moves, and never takes the keyboard from it.

use std::sync::{Arc, Mutex, PoisonError};

use objc2_app_kit::NSWindowStyleMask;
use objc2_foundation::NSSize;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

use super::super::popup_place::Place;
use super::super::{PhysicalPosition, PhysicalSize, PopupAttributes};
use super::app::main_thread;
use super::view::Part;
use super::window::{Handle, Native, Surface, set_transparent};
use super::{desktop, window_class};

// ========================================================================
// Data Structures
// ========================================================================

/// A popup open over a window, closed when dropped.
#[derive(Debug)]
pub(crate) struct PopupWindow(pub(super) Arc<PopupSurface>);

/// What a popup shares with the event loop.
#[derive(Debug)]
pub(super) struct PopupSurface {
    /// How far its shadow goes past it.
    margin: u32,
    native: Native,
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

    /// How far its shadow goes past it.
    pub(crate) fn margin(&self) -> u32 {
        self.0.margin
    }

    /// Its size with the margin around it.
    pub(crate) fn surface_size(&self) -> PhysicalSize<u32> {
        self.0.with_margin(self.inner_size())
    }

    /// Always: only its owner closes it.
    pub(crate) fn is_open(&self) -> bool {
        true
    }

    /// Where its top left corner is in the window it belongs to.
    pub(crate) fn position(&self) -> PhysicalPosition<i32> {
        self.0.place().position
    }
}

impl HasDisplayHandle for PopupWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}

impl HasWindowHandle for PopupWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.native.lend()
    }
}

// ========================================================================
// PopupSurface Implementations
// ========================================================================

impl PopupSurface {
    /// Opens a popup with `attributes` over `owner`. It is on the screen at
    /// once, as nothing can be drawn on it before, and see-through until
    /// something is.
    pub(super) fn open(owner: &Surface, attributes: &PopupAttributes) -> Self {
        let popup = Self {
            margin: attributes.margin.ceil() as u32,
            native: open_bare(Part::Beside(owner.handle)),
            owner: owner.handle,
            place: Mutex::new(place_beside(owner, attributes)),
        };
        popup.follow_place(owner);
        window_class::attach(popup.native.window(), owner.window());
        popup
    }

    /// Where it is now.
    fn place(&self) -> Place {
        *self.place.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves and sizes it as `attributes` over `owner` now say.
    pub(super) fn move_to(&self, owner: &Surface, attributes: &PopupAttributes) {
        let place = place_beside(owner, attributes);
        *self.place.lock().unwrap_or_else(PoisonError::into_inner) = place;
        self.follow_place(owner);
    }

    /// `size` with the margin around it.
    fn with_margin(&self, size: PhysicalSize<u32>) -> PhysicalSize<u32> {
        PhysicalSize::new(size.width + 2 * self.margin, size.height + 2 * self.margin)
    }

    /// Puts its window over `owner` where it is.
    fn follow_place(&self, owner: &Surface) {
        let place = self.place();
        let (x, y) = place.on_the_desktop();
        let margin = i32::try_from(self.margin).unwrap_or(0);
        let rect = desktop::rect_at(
            (x - margin, y - margin),
            self.with_margin(place.size),
            owner.status().scale_factor,
        );
        self.native.window().setFrame_display(rect, false);
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Opens a window that is `part` of one of misty's and only what is drawn on
/// it: without a frame, a shadow, or a color of its own.
pub(super) fn open_bare(part: Part) -> Native {
    let size = NSSize::new(1.0, 1.0);
    let window = window_class::open(size, NSWindowStyleMask::Borderless, false, main_thread());
    window.setHasShadow(false);
    set_transparent(&window, true);
    Native::new(window, part)
}

/// Where a popup with `attributes` over `owner` goes, off the menu bar and
/// the Dock.
fn place_beside(owner: &Surface, attributes: &PopupAttributes) -> Place {
    let scale_factor = owner.status().scale_factor;
    let placed = Place::beside(owner.content_corner(), attributes, |anchor| {
        Ok::<_, std::convert::Infallible>(desktop::room_around(anchor, scale_factor))
    });
    match placed {
        Ok(place) => place,
    }
}
