//! The label beside the pointer while something is dragged out of a window:
//! a surface the compositor carries along.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use smithay_client_toolkit::globals::GlobalData;
use smithay_client_toolkit::reexports::client::QueueHandle;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_backend::client::Backend;

use super::super::{LogicalSize, PhysicalPosition, PhysicalSize};
use super::state::State;
use super::window::surface_handle;

// ========================================================================
// Data Structures
// ========================================================================

/// The label of a drag, closed when dropped.
#[derive(Debug)]
pub(crate) struct DragIcon(pub(super) Arc<IconSurface>);

/// What the label shares with the event loop.
#[derive(Debug)]
pub(super) struct IconSurface {
    /// The connection, which lends the display's handle.
    backend: Backend,
    is_over: AtomicBool,
    size: PhysicalSize<u32>,
    pub(super) surface: WlSurface,
    /// Shows a buffer of physical pixels at the label's logical size.
    viewport: Option<WpViewport>,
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
    /// Drawn again after the drop it may wait for good: a compositor stops
    /// asking for frames of what it no longer shows.
    pub(crate) fn keeps_picture(&self) -> bool {
        true
    }
}

impl HasDisplayHandle for DragIcon {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.0.backend.display_handle()
    }
}

impl HasWindowHandle for DragIcon {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        surface_handle(&self.0.surface)
    }
}

// ========================================================================
// IconSurface Implementations
// ========================================================================

impl IconSurface {
    /// The surface of a label of `size`, drawn at `scale_factor`.
    pub(super) fn new(
        state: &State,
        queue: &QueueHandle<State>,
        backend: Backend,
        size: PhysicalSize<u32>,
        scale_factor: f64,
    ) -> Self {
        let surface = state.compositor.create_surface(queue);
        let viewporter = state.viewporter.as_ref();
        let viewport =
            viewporter.map(|viewporter| viewporter.get_viewport(&surface, queue, GlobalData));
        // Whole logical pixels, as Wayland counts it.
        let shown = LogicalSize::<f64>::new(
            (f64::from(size.width) / scale_factor).ceil(),
            (f64::from(size.height) / scale_factor).ceil(),
        );
        match &viewport {
            Some(viewport) => viewport.set_destination(shown.width as i32, shown.height as i32),
            None => surface.set_buffer_scale(scale_factor as i32),
        }
        Self {
            backend,
            is_over: AtomicBool::new(false),
            size: shown.to_physical(scale_factor),
            surface,
            viewport,
        }
    }

    /// Notes that the drag has ended, which took it off the screen.
    pub(super) fn end(&self) {
        self.is_over.store(true, Ordering::Relaxed);
    }
}

impl Drop for IconSurface {
    /// Lets go of what hangs on the surface before the surface itself.
    fn drop(&mut self) {
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.surface.destroy();
    }
}
