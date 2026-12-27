//! A popup on the X server: a window no window manager touches, so it is
//! placed here, beside its anchor and on the display.

use std::sync::{Arc, Mutex, PoisonError};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use x11rb::connection::Connection;
use x11rb::errors::{ConnectionError, ReplyError};
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{
    AtomEnum, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Rectangle, StackMode, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

use super::super::{
    Monitor, PhysicalPosition, PhysicalSize, PopupAttributes, PopupEdge, SystemError,
};
use super::outline::round_corners;
use super::server::Server;
use super::window::{Surface, handle_of, select_pointer, shortened};

// ========================================================================
// Data Structures
// ========================================================================

/// A popup open over a window, closed when dropped.
#[derive(Debug)]
pub(crate) struct PopupWindow(pub(super) Arc<PopupSurface>);

/// What a popup shares with the event loop.
#[derive(Debug)]
pub(super) struct PopupSurface {
    /// How round its window's corners are cut, 0 where it is see-through
    /// there.
    corner_radius: f64,
    /// The popup's number on the server.
    pub(super) id: u32,
    /// How far its window goes past it on every side, for its shadow.
    margin: u32,
    /// The window it belongs to, which gets its input.
    pub(super) owner: u32,
    /// Where it is now.
    place: Mutex<Place>,
    server: Arc<Server>,
}

/// Where a popup is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    /// Its top left corner, in the window it belongs to.
    pub(super) position: PhysicalPosition<i32>,
    pub(super) size: PhysicalSize<u32>,
    /// Where the content of its window was when it was last placed.
    window_position: PhysicalPosition<i32>,
}

/// A rectangle of the desktop, by its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    bottom: i32,
    left: i32,
    right: i32,
    top: i32,
}

// ========================================================================
// PopupWindow Implementations
// ========================================================================

impl PopupWindow {
    /// Its size.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        self.0.place().size
    }

    /// How far its window goes past it on every side.
    pub(crate) fn margin(&self) -> u32 {
        self.0.margin
    }

    /// The size of its window.
    pub(crate) fn surface_size(&self) -> PhysicalSize<u32> {
        self.0.area(self.0.place()).1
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
        self.0.server.display_handle()
    }
}

impl HasWindowHandle for PopupWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        handle_of(&self.0.id)
    }
}

// ========================================================================
// PopupSurface Implementations
// ========================================================================

impl PopupSurface {
    /// Opens a popup with `attributes` over `owner`. It is see-through until
    /// its first frame.
    pub(super) fn open(owner: &Surface, attributes: &PopupAttributes) -> Result<Self, SystemError> {
        let server = &owner.server;
        let Server {
            atoms, connection, ..
        } = &**server;
        let place = Place::beside(owner, attributes)?;
        let (corner_radius, margin) = match server.has_shadows() {
            true => (0.0, attributes.margin.ceil() as u32),
            false => (attributes.corner_radius, 0),
        };
        let id = connection.generate_id()?;
        let popup = Self {
            corner_radius,
            id,
            margin,
            owner: owner.id,
            place: Mutex::new(place),
            server: Arc::clone(server),
        };
        let ((left, top), size) = popup.area(place);
        let visual = server.visual(true);
        let shown = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .colormap(visual.colormap)
            .event_mask(EventMask::EXPOSURE)
            .override_redirect(1);
        connection
            .create_window(
                visual.depth,
                id,
                server.root,
                i16::try_from(left).unwrap_or(0),
                i16::try_from(top).unwrap_or(0),
                shortened(size.width),
                shortened(size.height),
                0,
                WindowClass::INPUT_OUTPUT,
                visual.id,
                &shown,
            )?
            .check()?;
        popup.leave_margin(place.size)?;
        round_corners(server, id, place.size, corner_radius)?;
        select_pointer(server, id)?;
        connection.change_property32(
            PropMode::REPLACE,
            id,
            atoms._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[atoms._NET_WM_WINDOW_TYPE_POPUP_MENU],
        )?;
        connection.change_property32(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_TRANSIENT_FOR,
            AtomEnum::WINDOW,
            &[owner.id],
        )?;
        connection.map_window(id)?;
        server.settle()?;
        Ok(popup)
    }

    /// Where it is now.
    pub(super) fn place(&self) -> Place {
        *self.place.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where its window's top left corner is in the window it belongs to.
    pub(super) fn corner(&self) -> PhysicalPosition<i32> {
        let PhysicalPosition { x, y } = self.place().position;
        let margin = self.margin.cast_signed();
        PhysicalPosition::new(x - margin, y - margin)
    }

    /// Where the top left corner of its window is on the desktop, across
    /// and down, and the window's size, with the popup at `place`.
    fn area(&self, place: Place) -> ((i32, i32), PhysicalSize<u32>) {
        let (left, top) = place.on_the_desktop();
        let margin = self.margin.cast_signed();
        let size = PhysicalSize::new(
            place.size.width + 2 * self.margin,
            place.size.height + 2 * self.margin,
        );
        ((left - margin, top - margin), size)
    }

    /// Leaves the pointer over its shadow to what is under that, the popup
    /// itself `size` large.
    fn leave_margin(&self, size: PhysicalSize<u32>) -> Result<(), ConnectionError> {
        if self.margin == 0 {
            return Ok(());
        }
        let margin = i16::try_from(self.margin).unwrap_or(i16::MAX);
        let popup = Rectangle {
            height: shortened(size.height),
            width: shortened(size.width),
            x: margin,
            y: margin,
        };
        self.server.connection.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            self.id,
            0,
            0,
            &[popup],
        )?;
        Ok(())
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

    /// Puts it over every window.
    pub(super) fn raise(&self) {
        let raised = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        self.server.ask(|connection| {
            connection.configure_window(self.id, &raised)?;
            Ok(())
        });
    }

    /// Moves and sizes it as `attributes` over `owner` now say.
    pub(super) fn move_to(
        &self,
        owner: &Surface,
        attributes: &PopupAttributes,
    ) -> Result<(), SystemError> {
        self.set_place(Place::beside(owner, attributes)?);
        // The next frame comes over the GPU's own connection, and one there
        // before the new size would be cleared by it.
        self.server.settle()?;
        Ok(())
    }

    /// Puts it at `place`.
    fn set_place(&self, place: Place) {
        *self.place.lock().unwrap_or_else(PoisonError::into_inner) = place;
        let ((left, top), size) = self.area(place);
        let moved = ConfigureWindowAux::new()
            .x(left)
            .y(top)
            .width(size.width)
            .height(size.height);
        self.server.ask(|connection| {
            connection.configure_window(self.id, &moved)?;
            round_corners(&self.server, self.id, place.size, self.corner_radius)?;
            self.leave_margin(place.size)
        });
    }
}

impl Drop for PopupSurface {
    fn drop(&mut self) {
        self.server.ask(|connection| {
            connection.destroy_window(self.id)?;
            Ok(())
        });
    }
}

// ========================================================================
// Place Implementations
// ========================================================================

impl Place {
    /// Where a popup with `attributes` over `owner` goes.
    fn beside(owner: &Surface, attributes: &PopupAttributes) -> Result<Self, SystemError> {
        let server = &owner.server;
        // Asked anew: a window manager need not tell each step of a move.
        let window_position = server.position_of(owner.id)?;
        let PopupAttributes {
            anchor_position,
            anchor_size,
            corner_radius: _,
            edge,
            margin: _,
            size,
        } = *attributes;
        let left = window_position.x + anchor_position.x.round() as i32;
        let top = window_position.y + anchor_position.y.round() as i32;
        let anchor = Area {
            bottom: top + anchor_size.height.round() as i32,
            left,
            right: left + anchor_size.width.round() as i32,
            top,
        };
        // Rounded up, so nothing at the edge is cut.
        let size = (
            (size.width.ceil() as i32).max(1),
            (size.height.ceil() as i32).max(1),
        );
        let area = place(edge, anchor, size, room_around(server, anchor)?);
        Ok(Self {
            position: PhysicalPosition::new(
                area.left - window_position.x,
                area.top - window_position.y,
            ),
            size: PhysicalSize::new(
                (area.right - area.left).unsigned_abs(),
                (area.bottom - area.top).unsigned_abs(),
            ),
            window_position,
        })
    }

    /// Its top left corner on the desktop, across and down.
    fn on_the_desktop(&self) -> (i32, i32) {
        (
            self.window_position.x + self.position.x,
            self.window_position.y + self.position.y,
        )
    }
}

// ========================================================================
// Area Implementations
// ========================================================================

impl Area {
    /// The area `monitor` shows.
    fn of(monitor: &Monitor) -> Self {
        let PhysicalPosition { x, y } = monitor.position;
        Self {
            bottom: y + monitor.size.height.cast_signed(),
            left: x,
            right: x + monitor.size.width.cast_signed(),
            top: y,
        }
    }

    /// What it has in common with `other`, if anything.
    fn intersection(self, other: Self) -> Option<Self> {
        let common = Self {
            bottom: self.bottom.min(other.bottom),
            left: self.left.max(other.left),
            right: self.right.min(other.right),
            top: self.top.max(other.top),
        };
        (common.left < common.right && common.top < common.bottom).then_some(common)
    }

    /// How far the point `x`, `y` is from it, across and down together.
    fn distance(&self, x: i32, y: i32) -> i32 {
        (x - x.clamp(self.left, self.right)).abs() + (y - y.clamp(self.top, self.bottom)).abs()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The part of the display `anchor` is on that is free for a popup: all of
/// it but the desktop's panels, where the window manager says.
fn room_around(server: &Server, anchor: Area) -> Result<Area, ReplyError> {
    let x = i32::midpoint(anchor.left, anchor.right);
    let y = i32::midpoint(anchor.top, anchor.bottom);
    let display = server
        .monitors()?
        .iter()
        .map(Area::of)
        .min_by_key(|display| display.distance(x, y));
    // There is always one; without, the popup is not held anywhere.
    let Some(display) = display else {
        return Ok(Area {
            bottom: i32::from(i16::MAX),
            left: 0,
            right: i32::from(i16::MAX),
            top: 0,
        });
    };
    let desktop = server.numbers(server.root, server.atoms._NET_CURRENT_DESKTOP);
    let desktop = desktop.first().copied().unwrap_or(0) as usize;
    let areas = server.numbers(server.root, server.atoms._NET_WORKAREA);
    let (areas, _) = areas.as_chunks::<4>();
    let free = areas.get(desktop).map(|area| {
        let [left, top, width, height] = area.map(u32::cast_signed);
        Area {
            bottom: top.saturating_add(height),
            left,
            right: left.saturating_add(width),
            top,
        }
    });
    Ok(free
        .and_then(|free| display.intersection(free))
        .unwrap_or(display))
}

/// Where a popup of `size`, its width and height, goes: at `edge` of
/// `anchor`, or at the opposite edge when only there `room` holds it; then
/// moved, and made smaller, as far as it takes to be in `room`.
fn place(edge: PopupEdge, anchor: Area, (width, height): (i32, i32), room: Area) -> Area {
    let first_that_fits = |starts: [i32; 2], length: i32, from: i32, to: i32| {
        let fits = |start: &i32| *start >= from && start + length <= to;
        starts.into_iter().find(fits).unwrap_or(starts[0])
    };
    let above = anchor.top - height;
    let below = anchor.bottom;
    let (left, top) = match edge {
        PopupEdge::Above => (
            anchor.left,
            first_that_fits([above, below], height, room.top, room.bottom),
        ),
        PopupEdge::Below => (
            anchor.left,
            first_that_fits([below, above], height, room.top, room.bottom),
        ),
        PopupEdge::Right => (
            first_that_fits(
                [anchor.right, anchor.left - width],
                width,
                room.left,
                room.right,
            ),
            anchor.top,
        ),
    };
    let width = width.min(room.right - room.left);
    let height = height.min(room.bottom - room.top);
    let left = left.clamp(room.left, room.right - width);
    let top = top.clamp(room.top, room.bottom - height);
    Area {
        bottom: top + height,
        left,
        right: left + width,
        top,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The area from `left` and `top`, `width` and `height` large.
    fn area(left: i32, top: i32, width: i32, height: i32) -> Area {
        Area {
            bottom: top + height,
            left,
            right: left + width,
            top,
        }
    }

    #[test]
    fn test_a_popup_flips_then_slides_then_shrinks_to_stay_on_its_display() {
        // The second display of a desktop, under a panel.
        let room = area(1920, 30, 1280, 994);
        let menu = (200, 300);
        let button = area(2000, 100, 80, 24);
        assert_eq!(
            place(PopupEdge::Below, button, menu, room),
            area(2000, 124, 200, 300)
        );
        let low = area(2000, 900, 80, 24);
        assert_eq!(
            place(PopupEdge::Below, low, menu, room),
            area(2000, 600, 200, 300)
        );
        assert_eq!(
            place(PopupEdge::Above, button, menu, room),
            area(2000, 124, 200, 300)
        );
        let far = area(3150, 100, 40, 24);
        assert_eq!(
            place(PopupEdge::Below, far, menu, room),
            area(3000, 124, 200, 300),
            "slid back from the right"
        );
        assert_eq!(
            place(PopupEdge::Right, far, menu, room),
            area(2950, 100, 200, 300)
        );
        assert_eq!(
            place(PopupEdge::Right, area(2000, 1000, 80, 24), menu, room),
            area(2080, 724, 200, 300),
            "slid up from the bottom"
        );
        assert_eq!(
            place(PopupEdge::Below, button, (200, 2000), room),
            area(2000, 30, 200, 994),
            "as tall as there is room for"
        );
    }
}
