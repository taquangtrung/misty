//! A window of Windows'.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

use super::super::{
    ColorScheme, CursorIcon, IconPixels, LogicalPosition, LogicalSize, OptionAsAlt,
    PhysicalPosition, PhysicalSize, PointerButton, ResizeDirection, SizeLimits, SystemError,
    WindowAttributes, WindowId,
};
use super::system::{self, Grip, Handle, Icon, Placement, Showing};

// ========================================================================
// Data Structures
// ========================================================================

/// An open window, closed when dropped.
#[derive(Debug)]
pub(crate) struct Window(pub(super) Arc<Surface>);

/// What a window shares with the event loop.
#[derive(Debug)]
pub(super) struct Surface {
    /// Whether the system draws its frame.
    pub(super) decorations: bool,
    pub(super) handle: Handle,
    status: Mutex<Status>,
    /// Whether the task bar lists it.
    taskbar: bool,
}

/// Where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PointerPlace {
    /// The window it is over, this one or a popup.
    pub(super) over: Handle,
    /// Where in this one.
    pub(super) position: (i32, i32),
}

/// What is known of a window now.
#[derive(Debug)]
pub(super) struct Status {
    /// The buttons held that were pressed over it.
    pub(super) buttons: Vec<PointerButton>,
    pub(super) cursor: CursorIcon,
    pub(super) focused: bool,
    icon: Option<Icon>,
    /// How to show it the first time, until it was.
    first: Option<Showing>,
    /// The sizes the user may give it.
    pub(super) limits: SizeLimits,
    /// Where the pointer is in it or a popup of it, if it is.
    pub(super) pointer: Option<PointerPlace>,
    /// Whether it is to be drawn.
    pub(super) redraw: bool,
    /// What it goes back to from filling the screen, while it does.
    pub(super) restored: Option<Placement>,
    pub(super) scale_factor: f64,
    pub(super) scheme: Option<ColorScheme>,
    /// Its size without the frame.
    pub(super) size: PhysicalSize<u32>,
    /// Where text is typed in it.
    pub(super) text_area: Option<(PhysicalPosition<f32>, PhysicalSize<f32>)>,
}

// ========================================================================
// Window Implementations
// ========================================================================

impl Window {
    // --------------------------------------------------------------------
    // What it is
    // --------------------------------------------------------------------

    /// The user's choice of light or dark windows.
    pub(crate) fn color_scheme(&self) -> Option<ColorScheme> {
        self.0.status().scheme
    }

    /// Whether it has the keyboard.
    pub(crate) fn has_focus(&self) -> bool {
        self.0.status().focused
    }

    /// Its name.
    pub(crate) fn id(&self) -> WindowId {
        self.0.handle.name()
    }

    /// Its size without the frame.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        self.0.status().size
    }

    /// Whether it fills the screen, covering the task bar.
    pub(crate) fn is_fullscreen(&self) -> bool {
        self.0.status().restored.is_some()
    }

    /// Whether it was shown. A popup opened before would be under it.
    pub(crate) fn is_on_screen(&self) -> bool {
        self.0.status().first.is_none()
    }

    /// Whether it fills the desktop.
    pub(crate) fn is_maximized(&self) -> bool {
        let first = self.0.status().first;
        match first {
            Some(first) => first == Showing::Maximized,
            None => system::is_maximized(self.0.handle),
        }
    }

    /// Where its outer top left corner is, or `None` while it is minimized.
    pub(crate) fn outer_position(&self) -> Option<PhysicalPosition<i32>> {
        self.0.outer_position()
    }

    /// Its physical pixels per logical pixel.
    pub(crate) fn scale_factor(&self) -> f64 {
        self.0.status().scale_factor
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// Windows has no word on when to draw next: presenting waits instead.
    pub(crate) fn pre_present_notify(&self) {}

    /// Asks for an event to draw it.
    pub(crate) fn request_redraw(&self) {
        self.0.status().redraw = true;
    }

    // --------------------------------------------------------------------
    // What is asked of it
    // --------------------------------------------------------------------

    /// Lets the user move it with the pointer, whose button is down. Does
    /// nothing when none is.
    pub(crate) fn drag(&self) {
        self.0.take_hold(Grip::Title);
    }

    /// Lets the user resize it from `edge`, as [`Window::drag`] moves it.
    pub(crate) fn drag_resize(&self, edge: ResizeDirection) {
        self.0.take_hold(Grip::Edge(edge));
    }

    /// Raises it and gives it the keyboard.
    pub(crate) fn focus(&self) {
        system::raise(self.0.handle);
    }

    /// Windows has the thread ask, not a window.
    pub(crate) fn keep_awake(&self, _awake: bool) {}

    /// Minimizes it.
    pub(crate) fn minimize(&self) {
        system::show(self.0.handle, Showing::Minimized);
    }

    /// Flashes its task bar entry until it comes to the front.
    pub(crate) fn request_attention(&self) {
        system::flash(self.0.handle);
    }

    /// Gives it `size` without the frame.
    pub(crate) fn resize(&self, size: LogicalSize<u32>) {
        let size = self.0.with_frame(size.to_physical(self.scale_factor()));
        system::set_outer_size(self.0.handle, size);
    }

    /// Whether it stays above other windows.
    pub(crate) fn set_always_on_top(&self, on_top: bool) {
        system::set_on_top(self.0.handle, on_top);
    }

    /// Shows the pointer over it as `cursor`.
    pub(crate) fn set_cursor(&self, cursor: CursorIcon) {
        let (before, is_over) = {
            let mut status = self.0.status();
            let before = std::mem::replace(&mut status.cursor, cursor);
            (before, status.pointer.is_some())
        };
        // Windows asks again only when the pointer moves.
        if before != cursor && is_over {
            system::show_cursor(cursor);
        }
    }

    /// Fills the screen with it, or puts it back.
    pub(crate) fn set_fullscreen(&self, fullscreen: bool) {
        let handle = self.0.handle;
        if fullscreen == self.is_fullscreen() {
            return;
        }
        if fullscreen {
            let restored = system::placement(handle);
            self.0.status().restored = Some(restored);
            system::fill_screen(handle);
            return;
        }
        let restored = self.0.status().restored.take();
        if let Some(restored) = restored {
            system::put_back(handle, &restored);
        }
    }

    /// Shows `icon` for it, or the system's default.
    pub(crate) fn set_icon(&self, icon: Option<&IconPixels>) {
        self.0.set_icon(icon);
    }

    /// Lets an input method compose in it, or passes keys through.
    pub(crate) fn set_ime_allowed(&self, allowed: bool) {
        system::allow_input_method(self.0.handle, allowed);
    }

    /// Has an input method keep its candidates beside the area of `size` at
    /// `position`.
    pub(crate) fn set_ime_area(&self, position: PhysicalPosition<f32>, size: PhysicalSize<f32>) {
        self.0.status().text_area = Some((position, size));
        self.0.place_candidates();
    }

    /// Fills the desktop with it, or puts it back.
    pub(crate) fn set_maximized(&self, maximized: bool) {
        let showing = match maximized {
            true => Showing::Maximized,
            false => Showing::Normal,
        };
        let is_waiting = {
            let first = &mut self.0.status().first;
            if first.is_some() {
                *first = Some(showing);
            }
            first.is_some()
        };
        if !is_waiting && maximized != self.is_maximized() {
            system::show(self.0.handle, showing);
        }
    }

    /// Has the user resize it within `limits` only.
    pub(crate) fn set_limits(&self, limits: SizeLimits) {
        let is_full = {
            let mut status = self.0.status();
            status.limits = limits;
            if let Some(restored) = &mut status.restored {
                restored.set_resizable(limits.resizable);
            }
            status.restored.is_some()
        };
        // Filling the screen it has no frame, and gets the new one after.
        if !is_full {
            system::set_resizable(self.0.handle, limits.resizable);
        }
    }

    /// Only macOS has Option keys.
    pub(crate) fn set_option_as_alt(&self, _keys: OptionAsAlt) {}

    /// Moves its outer top left corner to `position` on the desktop.
    pub(crate) fn set_position(&self, position: LogicalPosition<i32>) {
        system::move_to(self.0.handle, position.to_physical(self.scale_factor()));
    }

    /// The system draws the title bar and follows the user's settings.
    pub(crate) fn set_scheme(&self, _scheme: ColorScheme) {}

    /// Names it `title`.
    pub(crate) fn set_title(&self, title: &str) {
        system::set_title(self.0.handle, title);
    }

    /// Whether what is left transparent shows the desktop.
    pub(crate) fn set_transparent(&self, transparent: bool) {
        system::set_transparent(self.0.handle, transparent);
    }

    /// Shows it or hides it.
    pub(crate) fn set_visible(&self, visible: bool) {
        let handle = self.0.handle;
        if !visible {
            system::show(handle, Showing::Hidden);
            return;
        }
        let first = self.0.status().first.take();
        system::show(handle, first.unwrap_or(Showing::AsBefore));
        // The task bar lists only windows shown, so there is nothing to take
        // off it before.
        if !self.0.taskbar {
            system::leave_taskbar(handle);
        }
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.handle.lend()
    }
}

// ========================================================================
// Surface Implementations
// ========================================================================

impl Surface {
    /// Opens a window with `attributes`, hidden, which has its place and
    /// looks once it is settled. Windows keeps one that belongs to `parent`
    /// above it, and off the task bar.
    pub(super) fn open(
        attributes: &WindowAttributes,
        parent: Option<&Self>,
    ) -> Result<Self, SystemError> {
        let first = match (attributes.maximized, attributes.active) {
            (true, _) => Showing::Maximized,
            (false, true) => Showing::Normal,
            (false, false) => Showing::Inactive,
        };
        Ok(Self {
            decorations: attributes.decorations,
            handle: system::open_window(
                &attributes.title,
                attributes.always_on_top,
                parent.map(|parent| parent.handle),
            )?,
            status: Mutex::new(Status {
                buttons: Vec::new(),
                cursor: CursorIcon::Default,
                first: Some(first),
                focused: false,
                icon: None,
                limits: attributes.limits,
                pointer: None,
                redraw: false,
                restored: None,
                scale_factor: 1.0,
                scheme: None,
                size: PhysicalSize::new(0, 0),
                text_area: None,
            }),
            taskbar: attributes.taskbar,
        })
    }

    /// Gives it what `attributes` ask for, now that the loop knows it and
    /// answers what Windows asks about it.
    pub(super) fn settle(&self, attributes: &WindowAttributes) {
        let handle = self.handle;
        // The scale is that of the display it is on, so it goes there first.
        if let Some(position) = attributes.position {
            let scale_factor = system::scale_factor(handle);
            system::move_to(handle, position.to_physical(scale_factor));
        }
        let scale_factor = system::scale_factor(handle);
        let scheme = system::color_scheme();
        {
            let mut status = self.status();
            status.scale_factor = scale_factor;
            status.scheme = Some(scheme);
        }
        system::set_scheme(handle, scheme);
        if attributes.rounded && !self.decorations {
            system::round_corners(handle);
        }
        system::set_transparent(handle, attributes.transparent);
        if !attributes.limits.resizable {
            system::set_resizable(handle, false);
        }
        system::allow_fingers(handle);
        system::allow_input_method(handle, false);
        let size = self.with_frame(attributes.size.to_physical(scale_factor));
        system::set_outer_size(handle, size);
        self.status().size = system::inner_size(handle);
        self.set_icon(attributes.icon.as_ref());
    }

    /// Shows `icon` for it, or the system's default.
    fn set_icon(&self, icon: Option<&IconPixels>) {
        let icon = icon.and_then(|icon| {
            Icon::new(icon)
                .inspect_err(|error| log::warn!("the window icon was not set: {error}"))
                .ok()
        });
        system::set_icon(self.handle, icon.as_ref());
        // The one before is let go of once the window shows another.
        let before = std::mem::replace(&mut self.status().icon, icon);
        drop(before);
    }

    /// What is known of it now.
    pub(super) fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `size` with the frame the system draws around it.
    pub(super) fn with_frame(&self, size: PhysicalSize<u32>) -> PhysicalSize<u32> {
        match self.decorations {
            true => system::with_frame(self.handle, size),
            false => size,
        }
    }

    /// Has the system go on with the press held, as one on `grip`.
    fn take_hold(&self, grip: Grip) {
        if !self.status().buttons.is_empty() {
            system::take_hold(self.handle, grip);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        system::close(self.handle);
    }
}
