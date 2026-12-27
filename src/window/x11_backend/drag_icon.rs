//! The label beside the pointer while something is dragged out of a window:
//! a window of its own that follows the pointer and takes nothing from it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use x11rb::connection::Connection;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{
    AtomEnum, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

use super::super::{DragLabel, PhysicalPosition, PhysicalSize, SystemError};
use super::outline::round_corners;
use super::server::Server;
use super::window::{handle_of, shortened};

// ========================================================================
// Data Structures
// ========================================================================

/// The label of a drag, closed when dropped.
#[derive(Debug)]
pub(crate) struct DragIcon(pub(super) Arc<IconSurface>);

/// What the label shares with the event loop.
#[derive(Debug)]
pub(super) struct IconSurface {
    /// Its number on the server.
    pub(super) id: u32,
    is_over: AtomicBool,
    /// Where the part it shows is, from the pointer.
    position: PhysicalPosition<i32>,
    server: Arc<Server>,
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
    /// Here what other windows or the screen's edge hid of it is lost.
    pub(crate) fn keeps_picture(&self) -> bool {
        false
    }
}

impl HasDisplayHandle for DragIcon {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.0.server.display_handle()
    }
}

impl HasWindowHandle for DragIcon {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        handle_of(&self.0.id)
    }
}

// ========================================================================
// IconSurface Implementations
// ========================================================================

impl IconSurface {
    /// Shows `label` beside the pointer, now at `x`, `y` on the desktop: all
    /// of it where the desktop blends windows together, else only its box.
    pub(super) fn open(
        server: &Arc<Server>,
        label: &DragLabel,
        (x, y): (i16, i16),
    ) -> Result<Self, SystemError> {
        let (position, size) = match server.has_shadows() {
            true => (PhysicalPosition::new(0, 0), label.size),
            false => (label.box_position, label.box_size),
        };
        let connection = &server.connection;
        let atoms = &server.atoms;
        let visual = server.visual(true);
        let icon = Self {
            id: connection.generate_id()?,
            is_over: AtomicBool::new(false),
            position,
            server: Arc::clone(server),
            size,
        };
        let shown = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .colormap(visual.colormap)
            .event_mask(EventMask::EXPOSURE)
            .override_redirect(1);
        let (left, top) = icon.beside(x, y);
        connection
            .create_window(
                visual.depth,
                icon.id,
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
        connection.change_property32(
            PropMode::REPLACE,
            icon.id,
            atoms._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[atoms._NET_WM_WINDOW_TYPE_DND],
        )?;
        if !server.has_shadows() {
            round_corners(server, icon.id, size, label.corner_radius)?;
        }
        // The pointer finds what is under it.
        connection.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            icon.id,
            0,
            0,
            &[],
        )?;
        connection.map_window(icon.id)?;
        server.settle()?;
        Ok(icon)
    }

    /// Takes it along with the pointer to `x`, `y` on the desktop.
    pub(super) fn follow(&self, x: i16, y: i16) {
        let (left, top) = self.beside(x, y);
        let moved = ConfigureWindowAux::new().x(left).y(top);
        self.server.ask(|connection| {
            connection.configure_window(self.id, &moved)?;
            Ok(())
        });
    }

    /// Takes it off the screen: the drag has ended.
    pub(super) fn end(&self) {
        self.is_over.store(true, Ordering::Relaxed);
        self.server.ask(|connection| {
            connection.unmap_window(self.id)?;
            Ok(())
        });
    }

    /// Where it goes with the pointer at `x`, `y`, across and down.
    fn beside(&self, x: i16, y: i16) -> (i32, i32) {
        (
            i32::from(x) + self.position.x,
            i32::from(y) + self.position.y,
        )
    }
}

impl Drop for IconSurface {
    fn drop(&mut self) {
        self.server.ask(|connection| {
            connection.destroy_window(self.id)?;
            Ok(())
        });
    }
}
