//! A popup over an `xdg_popup`, which the compositor places beside its
//! anchor and keeps on the display.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use smithay_client_toolkit::compositor::{CompositorState, Region};
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::wp_viewport::WpViewport;
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_positioner::{
    Anchor, ConstraintAdjustment, Gravity,
};
use smithay_client_toolkit::shell::xdg::popup::Popup;
use smithay_client_toolkit::shell::xdg::{XdgPositioner, XdgShell};
use wayland_backend::client::Backend;

use super::super::{
    LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize, PopupEdge, SystemError, WindowId,
};
use super::window::surface_handle;

// ========================================================================
// Constants
// ========================================================================

/// The parts of a whole that Wayland counts scales in.
const SCALE_PARTS: i32 = 120;

/// How near a length is to a whole number to be one, past rounding errors.
const WHOLE_TOLERANCE: f64 = 1e-6;

// ========================================================================
// Data Structures
// ========================================================================

/// A popup open over a window, closed when dropped.
#[derive(Debug)]
pub(crate) struct PopupWindow(pub(super) Arc<PopupSurface>);

/// What a popup shares with the event loop.
#[derive(Debug)]
pub(super) struct PopupSurface {
    /// The connection, which lends the display's handle.
    pub(super) backend: Backend,
    /// Makes the region that takes the pointer.
    pub(super) compositor: Arc<CompositorState>,
    /// How far its surface goes past it on every side, for its shadow.
    pub(super) margin: i32,
    /// The window it belongs to, which gets its input.
    pub(super) owner: WindowId,
    /// Where the surface it is placed over is in that window.
    pub(super) parent_position: LogicalPosition<i32>,
    /// The popup as Wayland has it.
    pub(super) popup: Popup,
    /// The scale of the window it belongs to, which it is drawn at.
    pub(super) scale_factor: f64,
    /// What the compositor said of it.
    pub(super) status: Mutex<PopupStatus>,
    /// Shows a buffer of physical pixels at the popup's logical size.
    pub(super) viewport: Option<WpViewport>,
}

/// What the compositor said of a popup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PopupStatus {
    /// It closed the popup.
    Closed,
    /// It placed the popup.
    Open(LogicalRect),
    /// Nothing yet.
    Waiting,
}

/// A place in a window's logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LogicalRect {
    pub(super) position: LogicalPosition<i32>,
    pub(super) size: LogicalSize<i32>,
}

// ========================================================================
// PopupWindow Implementations
// ========================================================================

impl PopupWindow {
    /// Its size.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        let size = self
            .0
            .rect()
            .map_or(LogicalSize::new(1, 1), |rect| rect.size);
        size.to_physical(self.0.scale_factor)
    }

    /// How far its surface goes past it on every side.
    pub(crate) fn margin(&self) -> u32 {
        let margin = f64::from(self.0.margin) * self.0.scale_factor;
        margin.round() as u32
    }

    /// The size of its surface.
    pub(crate) fn surface_size(&self) -> PhysicalSize<u32> {
        let PhysicalSize { height, width } = self.inner_size();
        let margins = 2 * self.margin();
        PhysicalSize::new(width + margins, height + margins)
    }

    /// Whether the compositor still shows it.
    pub(crate) fn is_open(&self) -> bool {
        self.0.rect().is_some()
    }

    /// Where its top left corner is in the window it belongs to.
    pub(crate) fn position(&self) -> PhysicalPosition<i32> {
        self.0.position().to_physical(self.0.scale_factor)
    }
}

impl HasDisplayHandle for PopupWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.0.backend.display_handle()
    }
}

impl HasWindowHandle for PopupWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        surface_handle(self.0.popup.wl_surface())
    }
}

// ========================================================================
// PopupSurface Implementations
// ========================================================================

impl PopupSurface {
    /// What the compositor said of it, for one use; a panic while it was
    /// held left it usable.
    pub(super) fn status(&self) -> MutexGuard<'_, PopupStatus> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The Wayland surface the popup draws to.
    pub(super) fn wl_surface(&self) -> &WlSurface {
        self.popup.wl_surface()
    }

    /// Where it is in the window it belongs to, while it is open.
    pub(super) fn rect(&self) -> Option<LogicalRect> {
        match *self.status() {
            PopupStatus::Open(rect) => Some(rect),
            PopupStatus::Closed | PopupStatus::Waiting => None,
        }
    }

    /// Where its top left corner is in the window it belongs to.
    pub(super) fn position(&self) -> LogicalPosition<i32> {
        self.rect()
            .map_or(self.parent_position, |rect| rect.position)
    }

    /// Where its surface's top left corner is in the window it belongs to.
    pub(super) fn corner(&self) -> LogicalPosition<i32> {
        let LogicalPosition { x, y } = self.position();
        LogicalPosition::new(x - self.margin, y - self.margin)
    }

    /// Takes the place the compositor gave it, `position` over its parent
    /// and `size`, and tells the compositor, with the next frame, how its
    /// buffer is scaled.
    pub(super) fn configure(&self, position: (i32, i32), size: (i32, i32)) {
        let (width, height) = (size.0.max(1), size.1.max(1));
        let rect = LogicalRect {
            position: LogicalPosition::new(
                self.parent_position.x + position.0,
                self.parent_position.y + position.1,
            ),
            size: LogicalSize::new(width, height),
        };
        *self.status() = PopupStatus::Open(rect);
        self.popup
            .xdg_surface()
            .set_window_geometry(self.margin, self.margin, width, height);
        // The shadow leaves the pointer to what is under it.
        match Region::new(&*self.compositor) {
            Ok(region) => {
                region.add(self.margin, self.margin, width, height);
                self.wl_surface().set_input_region(Some(region.wl_region()));
            }
            Err(error) => log::warn!("a popup's shadow takes the pointer: {error}"),
        }
        let margins = 2 * self.margin;
        match &self.viewport {
            Some(viewport) => viewport.set_destination(width + margins, height + margins),
            None => self.wl_surface().set_buffer_scale(self.scale_factor as i32),
        }
    }
}

impl Drop for PopupSurface {
    /// Lets go of what hangs on the surface before the surface itself.
    fn drop(&mut self) {
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
    }
}

// ========================================================================
// LogicalRect Implementations
// ========================================================================

impl LogicalRect {
    /// The area of `size` at `position`, in pixels of `scale_factor` each
    /// logical one: never empty, which Wayland refuses.
    pub(super) fn covering(
        position: PhysicalPosition<f64>,
        size: PhysicalSize<f64>,
        scale_factor: f64,
    ) -> Self {
        let position = position.to_logical::<f64>(scale_factor);
        let size = size.to_logical::<f64>(scale_factor);
        let (left, top) = (position.x.round(), position.y.round());
        let (right, bottom) = (
            (position.x + size.width).round(),
            (position.y + size.height).round(),
        );
        Self {
            position: LogicalPosition::new(left as i32, top as i32),
            size: LogicalSize::new(
                ((right - left) as i32).max(1),
                ((bottom - top) as i32).max(1),
            ),
        }
    }

    /// Whether its middle lies in `other`.
    pub(super) fn is_in(&self, other: &Self) -> bool {
        let x = self.position.x + self.size.width / 2;
        let y = self.position.y + self.size.height / 2;
        (other.position.x..other.position.x + other.size.width).contains(&x)
            && (other.position.y..other.position.y + other.size.height).contains(&y)
    }

    /// The part of it in a surface of `size` at `position`, in that
    /// surface's coordinates and never empty: Wayland wants an anchor
    /// inside the surface a popup is placed over.
    fn within(&self, position: LogicalPosition<i32>, size: LogicalSize<i32>) -> Self {
        let clamp = |start: i32, length: i32, from: i32, room: i32| {
            let first = (start - from).clamp(0, (room - 1).max(0));
            let last = (start - from + length).clamp(first + 1, room.max(first + 1));
            (first, last - first)
        };
        let (x, width) = clamp(self.position.x, self.size.width, position.x, size.width);
        let (y, height) = clamp(self.position.y, self.size.height, position.y, size.height);
        Self {
            position: LogicalPosition::new(x, y),
            size: LogicalSize::new(width, height),
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The logical pixels that hold a margin of `margin` physical ones at
/// `scale_factor`: a whole number of both, so what is inside the margin is
/// not drawn between pixels.
pub(super) fn whole_margin(margin: f64, scale_factor: f64) -> i32 {
    let least = (margin / scale_factor).ceil() as i32;
    let is_whole = |logical: &i32| {
        let physical = f64::from(*logical) * scale_factor;
        (physical - physical.round()).abs() < WHOLE_TOLERANCE
    };
    (least..least + SCALE_PARTS).find(is_whole).unwrap_or(least)
}

/// Says to the compositor of `shell` where a popup of `size` goes: at
/// `edge` of `anchor`, which is in the coordinates of the window it belongs
/// to, over the surface at `parent` there; on the opposite edge, moved, or
/// made shorter where the display ends. Left and right are the other way
/// around when it is placed `from_right`.
pub(super) fn positioner(
    shell: &XdgShell,
    (edge, from_right): (PopupEdge, bool),
    anchor: LogicalRect,
    parent: LogicalRect,
    size: LogicalSize<i32>,
) -> Result<XdgPositioner, SystemError> {
    let positioner = XdgPositioner::new(shell)?;
    let anchor = anchor.within(parent.position, parent.size);
    positioner.set_anchor_rect(
        anchor.position.x,
        anchor.position.y,
        anchor.size.width,
        anchor.size.height,
    );
    positioner.set_size(size.width.max(1), size.height.max(1));
    let (corner, gravity) = match (edge, from_right) {
        (PopupEdge::Above, false) => (Anchor::TopLeft, Gravity::TopRight),
        (PopupEdge::Above, true) => (Anchor::TopRight, Gravity::TopLeft),
        (PopupEdge::Below, false) => (Anchor::BottomLeft, Gravity::BottomRight),
        (PopupEdge::Below, true) => (Anchor::BottomRight, Gravity::BottomLeft),
        (PopupEdge::Right, false) => (Anchor::TopRight, Gravity::BottomRight),
        (PopupEdge::Right, true) => (Anchor::TopLeft, Gravity::BottomLeft),
    };
    let flip = match edge {
        PopupEdge::Above | PopupEdge::Below => ConstraintAdjustment::FlipY,
        PopupEdge::Right => ConstraintAdjustment::FlipX,
    };
    positioner.set_anchor(corner);
    positioner.set_gravity(gravity);
    positioner.set_constraint_adjustment(
        flip | ConstraintAdjustment::SlideX
            | ConstraintAdjustment::SlideY
            | ConstraintAdjustment::ResizeY,
    );
    Ok(positioner)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> LogicalRect {
        LogicalRect {
            position: LogicalPosition::new(x, y),
            size: LogicalSize::new(width, height),
        }
    }

    #[test]
    fn test_an_anchor_is_kept_in_its_surface_and_never_empty() {
        let menu = rect(100, 400, 200, 300);
        let within = |anchor: LogicalRect| anchor.within(menu.position, menu.size);
        let item = rect(104, 500, 192, 24);
        assert_eq!(within(item), rect(4, 100, 192, 24));
        assert_eq!(within(rect(50, 390, 60, 20)), rect(0, 0, 10, 10));
        assert_eq!(within(rect(900, 900, 5, 5)), rect(199, 299, 1, 1));
        let under_title_bar = rect(0, -35, 640, 515);
        assert_eq!(
            rect(10, 20, 30, 24).within(under_title_bar.position, under_title_bar.size),
            rect(10, 55, 30, 24),
            "counted from the top of the title bar"
        );
        let pointer = LogicalRect::covering(
            PhysicalPosition::new(30.0, 45.0),
            PhysicalSize::new(0.0, 0.0),
            1.5,
        );
        assert_eq!(pointer, rect(20, 30, 1, 1));
        assert!(item.is_in(&menu) && !rect(0, 0, 10, 10).is_in(&menu));
    }

    #[test]
    fn test_a_margin_is_whole_in_both_kinds_of_pixels() {
        assert_eq!(whole_margin(16.0, 1.0), 16);
        assert_eq!(whole_margin(32.0, 2.0), 16);
        assert_eq!(whole_margin(20.0, 1.25), 16);
        assert_eq!(whole_margin(21.0, 1.25), 20, "17 would be 21.25");
        assert_eq!(whole_margin(1.0, 128.0 / 120.0), 15);
        assert_eq!(whole_margin(0.0, 1.5), 0, "no shadow, no margin");
    }
}
