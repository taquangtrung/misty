//! A window over an `xdg_toplevel`.

use std::ptr::NonNull;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    WaylandWindowHandle, WindowHandle,
};
use smithay_client_toolkit::compositor::{CompositorState, Region};
use smithay_client_toolkit::reexports::client::protocol::wl_seat::WlSeat;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::reexports::client::{Proxy as _, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use smithay_client_toolkit::reexports::protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::wp_viewport::WpViewport;
use smithay_client_toolkit::reexports::protocols::xdg::dialog::v1::client::xdg_dialog_v1::XdgDialogV1;
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::XdgSurface;
use smithay_client_toolkit::shell::xdg::window as xdg;
use wayland_backend::client::Backend;

use super::super::{
    ColorScheme, CursorIcon, IconPixels, LogicalPosition, LogicalSize, OptionAsAlt,
    PhysicalPosition, PhysicalSize, ResizeDirection, SizeLimits, WindowId,
};
use super::popup::LogicalRect;
use super::state::State;
use super::text_input::TextWish;
use super::title_bar::TitleBar;

// ========================================================================
// Data Structures
// ========================================================================

/// An open window, closed when dropped.
#[derive(Debug)]
pub(crate) struct Window(pub(super) Arc<Surface>);

/// What a window shares with the event loop.
#[derive(Debug)]
pub(super) struct Surface {
    /// The connection, which lends the display's handle.
    pub(super) backend: Backend,
    /// Makes the region the window covers whole.
    pub(super) compositor: Arc<CompositorState>,
    /// Says that the window is to be answered before the one it belongs to,
    /// where it is and the compositor can be told.
    pub(super) dialog: Option<XdgDialogV1>,
    /// Reports the window's scale, where the compositor has fractional ones.
    pub(super) fractional_scale: Option<WpFractionalScaleV1>,
    /// The window's name.
    pub(super) id: WindowId,
    /// Keeps the screen awake while the window shows and has one.
    pub(super) inhibitor: Mutex<Option<ZwpIdleInhibitorV1>>,
    /// The last press on any window, which a move or resize must name.
    pub(super) press: Arc<Mutex<Option<Press>>>,
    /// The queue the window's events come through.
    pub(super) queue: QueueHandle<State>,
    /// What changes while the window is open.
    pub(super) status: Mutex<Status>,
    /// The window as Wayland has it.
    pub(super) toplevel: xdg::Window,
    /// The title bar, where misty draws it. After the toplevel, so that is
    /// destroyed first and takes the bar off the screen with it.
    pub(super) title_bar: Mutex<TitleBar>,
    /// Shows a buffer of physical pixels at the window's logical size.
    pub(super) viewport: Option<WpViewport>,
}

/// What changes while a window is open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Status {
    /// Whether the user is to be pointed to it, not yet asked for.
    pub(super) attention: bool,
    /// Whether it is to keep the screen awake, for the event loop to ask.
    pub(super) awake: bool,
    /// Whether the compositor has said how big the window may be; nothing
    /// may be drawn before.
    pub(super) configured: bool,
    /// The shape the pointer has over the window.
    pub(super) cursor: CursorIcon,
    /// Whether it has the keyboard.
    pub(super) focused: bool,
    /// Whether it fills the screen.
    pub(super) fullscreen: bool,
    /// The sizes the user may give it.
    pub(super) limits: SizeLimits,
    /// Whether it fills the desktop.
    pub(super) maximized: bool,
    /// Whether it is to be brought to the front, not yet asked for.
    pub(super) raise: bool,
    /// Whether a redraw was asked for and not yet told.
    pub(super) redraw: bool,
    /// The size it had before the app chose the one it has, if the app did
    /// since the compositor last gave it another.
    pub(super) replaced: Option<LogicalSize<u32>>,
    /// Its size when last neither maximized nor filling the screen.
    pub(super) restored: LogicalSize<u32>,
    /// Its physical pixels per logical pixel.
    pub(super) scale_factor: f64,
    /// Its size.
    pub(super) size: LogicalSize<u32>,
    /// Whether and where text is composed in it.
    pub(super) text: TextWish,
    /// Whether the compositor keeps it beside others or an edge, at the size
    /// it gives it.
    pub(super) tiled: bool,
    /// Whether what is left transparent shows the desktop.
    pub(super) transparent: bool,
    /// Whether the compositor has yet to show the last frame, so another
    /// would be drawn for nothing.
    pub(super) waiting: bool,
    /// The size the app asked for, for the event loop to give it.
    pub(super) wanted: Option<LogicalSize<u32>>,
}

/// A press of a pointer button or finger, as a request that must follow
/// from one names it.
#[derive(Clone, Debug)]
pub(super) struct Press {
    pub(super) seat: WlSeat,
    pub(super) serial: u32,
}

// ========================================================================
// Window Implementations
// ========================================================================

impl Window {
    // --------------------------------------------------------------------
    // What it is
    // --------------------------------------------------------------------

    /// Wayland does not say here; the desktop's settings do.
    pub(crate) fn color_scheme(&self) -> Option<ColorScheme> {
        None
    }

    /// Whether it has the keyboard.
    pub(crate) fn has_focus(&self) -> bool {
        self.0.status().focused
    }

    /// Its name.
    pub(crate) fn id(&self) -> WindowId {
        self.0.id
    }

    /// Its size without the frame.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        self.0.status().physical_size()
    }

    /// Whether it fills the screen, covering the task bar.
    pub(crate) fn is_fullscreen(&self) -> bool {
        self.0.status().fullscreen
    }

    /// Whether it fills the desktop.
    pub(crate) fn is_maximized(&self) -> bool {
        self.0.status().maximized
    }

    /// Wayland does not say where windows are.
    pub(crate) fn outer_position(&self) -> Option<PhysicalPosition<i32>> {
        None
    }

    /// Its physical pixels per logical pixel.
    pub(crate) fn scale_factor(&self) -> f64 {
        self.0.status().scale_factor
    }

    /// Always `None`: this is Wayland.
    pub(crate) fn x11_id(&self) -> Option<u32> {
        None
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// Asks the compositor to say when it wants the frame after the one
    /// about to be presented.
    pub(crate) fn pre_present_notify(&self) {
        let mut status = self.0.status();
        if !status.waiting {
            status.waiting = true;
            let surface = self.0.toplevel.wl_surface();
            surface.frame(&self.0.queue, surface.clone());
        }
    }

    /// Asks for an event to draw it.
    pub(crate) fn request_redraw(&self) {
        self.0.status().redraw = true;
    }

    // --------------------------------------------------------------------
    // What is asked of it
    // --------------------------------------------------------------------

    /// Lets the user move it with the pointer, whose button is down. Does
    /// nothing when none has been.
    pub(crate) fn drag(&self) {
        if let Some(press) = self.0.last_press() {
            self.0.toplevel.move_(&press.seat, press.serial);
        }
    }

    /// Lets the user resize it from `edge`, as [`Window::drag`] moves it.
    pub(crate) fn drag_resize(&self, edge: ResizeDirection) {
        let edge = match edge {
            ResizeDirection::East => ResizeEdge::Right,
            ResizeDirection::North => ResizeEdge::Top,
            ResizeDirection::NorthEast => ResizeEdge::TopRight,
            ResizeDirection::NorthWest => ResizeEdge::TopLeft,
            ResizeDirection::South => ResizeEdge::Bottom,
            ResizeDirection::SouthEast => ResizeEdge::BottomRight,
            ResizeDirection::SouthWest => ResizeEdge::BottomLeft,
            ResizeDirection::West => ResizeEdge::Left,
        };
        if let Some(press) = self.0.last_press() {
            self.0.toplevel.resize(&press.seat, press.serial, edge);
        }
    }

    /// Brings it to the front with the keyboard, asked for by the event loop.
    /// The compositor may only mark it as wanting attention.
    pub(crate) fn focus(&self) {
        self.0.status().raise = true;
    }

    /// Keeps the screen awake while it shows, asked for by the event loop.
    pub(crate) fn keep_awake(&self, awake: bool) {
        self.0.status().awake = awake;
    }

    /// Minimizes it.
    pub(crate) fn minimize(&self) {
        self.0.toplevel.set_minimized();
    }

    /// Has the compositor mark it, asked for by the event loop.
    pub(crate) fn request_attention(&self) {
        self.0.status().attention = true;
    }

    /// Gives it `size`, by the event loop.
    pub(crate) fn resize(&self, size: LogicalSize<u32>) {
        self.0.status().wanted = Some(size);
    }

    /// Wayland lets no app keep its windows above others.
    pub(crate) fn set_always_on_top(&self, _on_top: bool) {}

    /// Shows the pointer over it as `cursor`, set by the event loop.
    pub(crate) fn set_cursor(&self, cursor: CursorIcon) {
        self.0.status().cursor = cursor;
    }

    /// Fills the screen with it, or puts it back.
    pub(crate) fn set_fullscreen(&self, fullscreen: bool) {
        match fullscreen {
            true => self.0.toplevel.set_fullscreen(None),
            false => self.0.toplevel.unset_fullscreen(),
        }
    }

    /// A desktop finds a Wayland window's icon by its app's id.
    pub(crate) fn set_icon(&self, _icon: Option<&IconPixels>) {}

    /// Lets an input method compose in it, told by the event loop.
    pub(crate) fn set_ime_allowed(&self, allowed: bool) {
        self.0.status().text.allowed = allowed;
    }

    /// Has an input method keep its candidates beside the area of `size` at
    /// `position`, told by the event loop.
    pub(crate) fn set_ime_area(&self, position: PhysicalPosition<f32>, size: PhysicalSize<f32>) {
        let mut status = self.0.status();
        let area = LogicalRect::covering(position.cast(), size.cast(), status.scale_factor);
        status.text.area = Some(area);
    }

    /// Fills the desktop with it, or puts it back.
    pub(crate) fn set_maximized(&self, maximized: bool) {
        match maximized {
            true => self.0.toplevel.set_maximized(),
            false => self.0.toplevel.unset_maximized(),
        }
    }

    /// Has the user resize it within `limits` only.
    pub(crate) fn set_limits(&self, limits: SizeLimits) {
        {
            let mut status = self.0.status();
            status.limits = limits;
            // The compositor takes them with the next frame.
            status.redraw = true;
        }
        self.0.apply_size();
    }

    /// Only macOS has Option keys.
    pub(crate) fn set_option_as_alt(&self, _keys: OptionAsAlt) {}

    /// Wayland lets no app place its windows.
    pub(crate) fn set_position(&self, _position: LogicalPosition<i32>) {}

    /// Draws its title bar, where that is misty's, for `scheme`.
    pub(crate) fn set_scheme(&self, scheme: ColorScheme) {
        self.0.title_bar().set_scheme(scheme);
    }

    /// Names it `title`.
    pub(crate) fn set_title(&self, title: &str) {
        self.0.toplevel.set_title(title);
        self.0.title_bar().set_title(title);
    }

    /// Whether what is left transparent shows the desktop.
    pub(crate) fn set_transparent(&self, transparent: bool) {
        self.0.status().transparent = transparent;
        self.0.apply_size();
    }

    /// Wayland shows a window by its first frame and cannot hide it after.
    pub(crate) fn set_visible(&self, _visible: bool) {}
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.0.backend.display_handle()
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        surface_handle(self.0.toplevel.wl_surface())
    }
}

// ========================================================================
// Surface Implementations
// ========================================================================

impl Surface {
    /// What changes while the window is open, for one use; a panic while it
    /// was held left it usable.
    pub(super) fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The title bar, held as [`Surface::status`] is and never with it.
    pub(super) fn title_bar(&self) -> MutexGuard<'_, TitleBar> {
        self.title_bar
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The Wayland surface the window draws to.
    pub(super) fn wl_surface(&self) -> &WlSurface {
        self.toplevel.wl_surface()
    }

    /// Tells the compositor, with the next frame, how big the window is, how
    /// its buffer is scaled, and whether it covers what is behind it.
    pub(super) fn apply_size(&self) {
        let Status {
            limits,
            restored,
            scale_factor,
            size,
            transparent,
            ..
        } = *self.status();
        let (width, height) = (size.width as i32, size.height as i32);
        let mut title_bar = self.title_bar();
        title_bar.resize(size);
        let whole = title_bar.around(size);
        self.toplevel.xdg_surface().set_window_geometry(
            whole.position.x,
            whole.position.y,
            whole.size.width,
            whole.size.height,
        );
        let limit = |size: Option<LogicalSize<u32>>| {
            size.map(|size| title_bar.around(size).size.cast::<u32>().into())
        };
        let (min, max) = limits.around(restored);
        self.toplevel.set_min_size(limit(min));
        self.toplevel.set_max_size(limit(max));
        match &self.viewport {
            Some(viewport) => viewport.set_destination(width, height),
            None => self.wl_surface().set_buffer_scale(scale_factor as i32),
        }
        let covered = match transparent {
            true => None,
            false => Region::new(&*self.compositor).ok(),
        };
        if let Some(region) = &covered {
            region.add(0, 0, width, height);
        }
        self.wl_surface()
            .set_opaque_region(covered.as_ref().map(Region::wl_region));
    }

    /// The last press, if there has been one.
    pub(super) fn last_press(&self) -> Option<Press> {
        let press = self.press.lock().unwrap_or_else(PoisonError::into_inner);
        press.clone()
    }
}

impl Drop for Surface {
    /// Lets go of what hangs on the surface before the surface itself, which
    /// goes with the toplevel.
    fn drop(&mut self) {
        if let Some(dialog) = &self.dialog {
            dialog.destroy();
        }
        let inhibitor = self
            .inhibitor
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(inhibitor) = inhibitor.take() {
            inhibitor.destroy();
        }
        if let Some(fractional_scale) = &self.fractional_scale {
            fractional_scale.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
    }
}

// ========================================================================
// Status Implementations
// ========================================================================

impl Status {
    /// The window's size in the pixels it is drawn with.
    pub(super) fn physical_size(&self) -> PhysicalSize<u32> {
        self.size.to_physical(self.scale_factor)
    }

    /// Takes the size the app asked for, if it did and the compositor leaves
    /// it to choose, and says whether that is a change.
    pub(super) fn take_wanted(&mut self) -> bool {
        // Asked for before the compositor first spoke, it waits.
        if !self.configured {
            return false;
        }
        let Some(size) = self.wanted.take() else {
            return false;
        };
        if self.fullscreen || self.maximized || self.tiled || size == self.size {
            return false;
        }
        self.replaced.get_or_insert(self.size);
        self.restored = size;
        self.size = size;
        self.redraw = true;
        true
    }

    /// Takes the state the compositor gives the window, its size `width` by
    /// `height` where it says one, and says whether the size changed. A
    /// window left to choose goes back to the size it had before it was
    /// maximized, as far as that fits in `bounds`.
    ///
    /// A compositor repeats the last size it gave with every change of state,
    /// the focus say, so one sent before it saw the size the app chose has
    /// the size that one replaced. Taking it would have the two sizes follow
    /// each other for good, each crossing the other on its way.
    pub(super) fn configure(
        &mut self,
        (width, height): (Option<u32>, Option<u32>),
        bounds: Option<LogicalSize<u32>>,
        maximized: bool,
        fullscreen: bool,
    ) -> bool {
        let own = bounds.map_or(self.restored, |bounds| {
            LogicalSize::new(
                self.restored.width.min(bounds.width),
                self.restored.height.min(bounds.height),
            )
        });
        let told = LogicalSize::new(width.unwrap_or(own.width), height.unwrap_or(own.height));
        let chooses = !(maximized || fullscreen || self.tiled);
        let size = match chooses && self.replaced == Some(told) {
            true => self.size,
            false => told,
        };
        if size != self.size {
            self.replaced = None;
        }
        let changed = size != self.size || !self.configured;
        self.configured = true;
        self.fullscreen = fullscreen;
        self.maximized = maximized;
        self.size = size;
        if !(maximized || fullscreen) {
            self.restored = size;
        }
        changed
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The handle of `surface`, which its owner destroys only when dropped.
#[allow(unsafe_code)]
pub(super) fn surface_handle(surface: &WlSurface) -> Result<WindowHandle<'_>, HandleError> {
    let pointer = NonNull::new(surface.id().as_ptr().cast()).ok_or(HandleError::Unavailable)?;
    let handle = RawWindowHandle::Wayland(WaylandWindowHandle::new(pointer));
    // SAFETY: the pointer is a `wl_surface` libwayland made, alive while the
    // window or popup owning it is, which the handle's lifetime borrows.
    Ok(unsafe { WindowHandle::borrow_raw(handle) })
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> Status {
        let size = LogicalSize::new(640, 480);
        Status {
            configured: false,
            attention: false,
            awake: false,
            cursor: CursorIcon::Default,
            focused: false,
            fullscreen: false,
            limits: SizeLimits {
                max: None,
                min: None,
                resizable: true,
            },
            maximized: false,
            raise: false,
            redraw: false,
            replaced: None,
            restored: size,
            scale_factor: 1.5,
            size,
            text: TextWish::default(),
            tiled: false,
            transparent: false,
            waiting: false,
            wanted: None,
        }
    }

    #[test]
    fn test_a_window_goes_back_to_the_size_it_had_before_it_was_maximized() {
        let mut status = status();
        assert!(
            status.configure((None, None), None, false, false),
            "first told"
        );
        assert_eq!(status.size, LogicalSize::new(640, 480), "its own choice");
        assert!(status.configure((Some(800), Some(500)), None, false, false));
        assert!(status.configure((Some(1920), Some(1080)), None, true, false));
        assert!(status.configure((Some(1920), Some(1100)), None, false, true));
        assert!(status.configure((None, None), None, false, false));
        assert_eq!(status.size, LogicalSize::new(800, 500));
        assert!(
            !status.configure((None, None), None, false, false),
            "no change"
        );
    }

    #[test]
    fn test_a_window_left_to_choose_stays_on_a_small_display() {
        let mut status = status();
        let bounds = Some(LogicalSize::new(1024, 400));
        status.configure((None, None), bounds, false, false);
        assert_eq!(status.size, LogicalSize::new(640, 400));
        status.configure((Some(900), Some(500)), bounds, false, false);
        assert_eq!(status.size, LogicalSize::new(900, 500), "told, not chosen");
    }

    #[test]
    fn test_a_size_asked_for_is_taken_only_where_the_window_may_choose() {
        let mut status = status();
        let size = LogicalSize::new(300, 200);
        status.wanted = Some(size);
        assert!(!status.take_wanted(), "not before it was told anything");
        status.configure((None, None), None, false, false);
        assert!(status.take_wanted());
        assert_eq!((status.size, status.restored), (size, size));
        status.configure((Some(1920), Some(1080)), None, true, false);
        status.wanted = Some(LogicalSize::new(400, 400));
        assert!(!status.take_wanted(), "maximized");
        assert_eq!(status.restored, size);
    }

    #[test]
    fn test_a_size_the_app_replaced_is_not_taken_back_when_repeated() {
        let mut status = status();
        let (old, chosen) = (LogicalSize::new(700, 100), LogicalSize::new(420, 260));
        let told_old = (Some(old.width), Some(old.height));
        status.configure(told_old, None, false, false);
        status.wanted = Some(chosen);
        assert!(status.take_wanted());
        assert!(!status.configure(told_old, None, false, false), "late");
        assert!(!status.configure(told_old, None, false, false), "again");
        assert_eq!((status.size, status.restored), (chosen, chosen));
        assert!(status.configure((Some(500), Some(300)), None, false, false));
        assert!(
            status.configure(told_old, None, false, false),
            "sized back by the user"
        );
        status.wanted = Some(chosen);
        assert!(status.take_wanted());
        status.tiled = true;
        assert!(
            status.configure(told_old, None, false, false),
            "beside others, it does not choose"
        );
    }

    #[test]
    fn test_a_window_is_drawn_at_its_fractional_scale() {
        assert_eq!(status().physical_size(), PhysicalSize::new(960, 720));
    }
}
