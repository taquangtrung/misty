//! A window over winit's.

use winit::event_loop::ActiveEventLoop;
#[cfg(target_os = "macos")]
use winit::platform::macos::{
    OptionAsAlt as WinitOptionAsAlt, WindowAttributesExtMacOS, WindowExtMacOS,
};
#[cfg(target_os = "windows")]
use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
use winit::platform::{
    wayland::WindowAttributesExtWayland,
    x11::{WindowAttributesExtX11, WindowType},
};
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
use winit::raw_window_handle::RawWindowHandle;
use winit::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use winit::window::{self, Fullscreen, Icon, UserAttentionType, WindowLevel};

use super::super::{
    ColorScheme, CursorIcon, IconPixels, LogicalPosition, LogicalSize, OptionAsAlt,
    PhysicalPosition, PhysicalSize, ResizeDirection, SizeLimits, SystemError, WindowAttributes,
    WindowId,
};
use super::event::scheme_of;

// ========================================================================
// Data Structures
// ========================================================================

/// An open window, closed when dropped.
#[derive(Debug)]
pub(crate) struct Window(pub(super) window::Window);

// ========================================================================
// Window Implementations
// ========================================================================

impl Window {
    /// Opens a window with `attributes`, hidden.
    pub(super) fn open(
        event_loop: &ActiveEventLoop,
        attributes: &WindowAttributes,
    ) -> Result<Self, SystemError> {
        Ok(Self(
            event_loop.create_window(winit_attributes(attributes))?,
        ))
    }

    // --------------------------------------------------------------------
    // What it is
    // --------------------------------------------------------------------

    /// Its light or dark frame, where the system says.
    pub(crate) fn color_scheme(&self) -> Option<ColorScheme> {
        self.0.theme().map(scheme_of)
    }

    /// Whether it has the keyboard.
    pub(crate) fn has_focus(&self) -> bool {
        self.0.has_focus()
    }

    /// Its name.
    pub(crate) fn id(&self) -> WindowId {
        id_of(self.0.id())
    }

    /// Its size without the frame.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        self.0.inner_size()
    }

    /// Whether it fills the screen, covering the task bar.
    pub(crate) fn is_fullscreen(&self) -> bool {
        self.0.fullscreen().is_some()
    }

    /// Whether it fills the desktop.
    pub(crate) fn is_maximized(&self) -> bool {
        self.0.is_maximized()
    }

    /// Where its outer top left corner is, or `None` where the system does
    /// not say.
    pub(crate) fn outer_position(&self) -> Option<PhysicalPosition<i32>> {
        self.0.outer_position().ok()
    }

    /// Its physical pixels per logical pixel.
    pub(crate) fn scale_factor(&self) -> f64 {
        self.0.scale_factor()
    }

    /// Its id on the X server, or `None` on Wayland.
    #[cfg(all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    ))]
    pub(crate) fn x11_id(&self) -> Option<u32> {
        match self.0.window_handle().ok()?.as_raw() {
            RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
            RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
            _ => None,
        }
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// Tells the system a frame is about to be presented.
    pub(crate) fn pre_present_notify(&self) {
        self.0.pre_present_notify();
    }

    /// Asks for an event to draw it.
    pub(crate) fn request_redraw(&self) {
        self.0.request_redraw();
    }

    // --------------------------------------------------------------------
    // What is asked of it
    // --------------------------------------------------------------------

    /// Lets the user move it with the pointer, whose button is down. Does
    /// nothing when none is, or where the system cannot.
    pub(crate) fn drag(&self) {
        let _ = self.0.drag_window();
    }

    /// Lets the user resize it from `edge`, as [`Window::drag`] moves it.
    pub(crate) fn drag_resize(&self, edge: ResizeDirection) {
        let _ = self.0.drag_resize_window(match edge {
            ResizeDirection::East => window::ResizeDirection::East,
            ResizeDirection::North => window::ResizeDirection::North,
            ResizeDirection::NorthEast => window::ResizeDirection::NorthEast,
            ResizeDirection::NorthWest => window::ResizeDirection::NorthWest,
            ResizeDirection::South => window::ResizeDirection::South,
            ResizeDirection::SouthEast => window::ResizeDirection::SouthEast,
            ResizeDirection::SouthWest => window::ResizeDirection::SouthWest,
            ResizeDirection::West => window::ResizeDirection::West,
        });
    }

    /// Raises it and gives it the keyboard.
    pub(crate) fn focus(&self) {
        self.0.focus_window();
    }

    /// Winit asks no system for it.
    pub(crate) fn keep_awake(&self, _awake: bool) {}

    /// Minimizes it.
    pub(crate) fn minimize(&self) {
        self.0.set_minimized(true);
    }

    /// Has the desktop point the user to it.
    pub(crate) fn request_attention(&self) {
        self.0
            .request_user_attention(Some(UserAttentionType::Informational));
    }

    /// Gives it `size` without the frame.
    pub(crate) fn resize(&self, size: LogicalSize<u32>) {
        let _ = self.0.request_inner_size(size);
    }

    /// Whether it stays above other windows.
    pub(crate) fn set_always_on_top(&self, on_top: bool) {
        self.0.set_window_level(level_of(on_top));
    }

    /// Shows the pointer over it as `cursor`.
    pub(crate) fn set_cursor(&self, cursor: CursorIcon) {
        self.0.set_cursor(cursor);
    }

    /// Fills the screen with it, or puts it back.
    pub(crate) fn set_fullscreen(&self, fullscreen: bool) {
        self.0
            .set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
    }

    /// Shows `icon` for it, or the system's default.
    pub(crate) fn set_icon(&self, icon: Option<&IconPixels>) {
        self.0.set_window_icon(icon.and_then(winit_icon));
    }

    /// Lets an input method compose in it, or passes keys through.
    pub(crate) fn set_ime_allowed(&self, allowed: bool) {
        self.0.set_ime_allowed(allowed);
    }

    /// Has an input method keep its candidates beside the area of `size` at
    /// `position`.
    pub(crate) fn set_ime_area(&self, position: PhysicalPosition<f32>, size: PhysicalSize<f32>) {
        self.0.set_ime_cursor_area(position, size);
    }

    /// Fills the desktop with it, or puts it back.
    pub(crate) fn set_maximized(&self, maximized: bool) {
        self.0.set_maximized(maximized);
    }

    /// Has the user resize it within `limits` only.
    pub(crate) fn set_limits(&self, limits: SizeLimits) {
        self.0.set_min_inner_size(limits.min);
        self.0.set_max_inner_size(limits.max);
        self.0.set_resizable(limits.resizable);
    }

    /// Makes the Option keys `keys` names act as Alt; only macOS has them.
    pub(crate) fn set_option_as_alt(&self, keys: OptionAsAlt) {
        #[cfg(target_os = "macos")]
        self.0.set_option_as_alt(winit_option_as_alt(keys));
        #[cfg(not(target_os = "macos"))]
        let _ = keys;
    }

    /// Moves its outer top left corner to `position` on the desktop.
    pub(crate) fn set_position(&self, position: LogicalPosition<i32>) {
        self.0.set_outer_position(position);
    }

    /// The system follows the user's settings itself.
    pub(crate) fn set_scheme(&self, _scheme: ColorScheme) {}

    /// Names it `title`.
    pub(crate) fn set_title(&self, title: &str) {
        self.0.set_title(title);
    }

    /// Whether what is left transparent shows the desktop.
    pub(crate) fn set_transparent(&self, transparent: bool) {
        self.0.set_transparent(transparent);
    }

    /// Shows it or hides it.
    pub(crate) fn set_visible(&self, visible: bool) {
        self.0.set_visible(visible);
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.0.display_handle()
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.window_handle()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The name of the window winit names `id`.
pub(super) fn id_of(id: window::WindowId) -> WindowId {
    WindowId::from(u64::from(id))
}

/// How winit names whether a window stays above others.
fn level_of(on_top: bool) -> WindowLevel {
    match on_top {
        true => WindowLevel::AlwaysOnTop,
        false => WindowLevel::Normal,
    }
}

/// `attributes` as winit takes them. Only Windows takes a parent through it:
/// winit has none for the others that is safe to give.
fn winit_attributes(attributes: &WindowAttributes) -> window::WindowAttributes {
    let mut winit = window::WindowAttributes::default()
        .with_active(attributes.active)
        .with_decorations(attributes.decorations)
        .with_inner_size(attributes.size)
        .with_maximized(attributes.maximized)
        .with_title(attributes.title.as_str())
        .with_transparent(attributes.transparent)
        .with_visible(false)
        .with_window_icon(attributes.icon.as_ref().and_then(winit_icon))
        .with_window_level(level_of(attributes.always_on_top))
        .with_resizable(attributes.limits.resizable);
    if let Some(position) = attributes.position {
        winit = winit.with_position(position);
    }
    if let Some(min_size) = attributes.limits.min {
        winit = winit.with_min_inner_size(min_size);
    }
    if let Some(max_size) = attributes.limits.max {
        winit = winit.with_max_inner_size(max_size);
    }
    with_platform_attributes(winit, attributes)
}

/// `winit` with what `attributes` ask of macOS alone.
#[cfg(target_os = "macos")]
fn with_platform_attributes(
    winit: window::WindowAttributes,
    attributes: &WindowAttributes,
) -> window::WindowAttributes {
    let winit = winit.with_option_as_alt(winit_option_as_alt(attributes.option_as_alt));
    // A rounded frameless window keeps the system's frame, its title bar
    // see-through and hidden with its buttons under the app's own, so the
    // system rounds its corners and casts its shadow.
    match attributes.rounded && !attributes.decorations {
        true => winit
            .with_decorations(true)
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_titlebar_buttons_hidden(true)
            .with_fullsize_content_view(true),
        false => winit,
    }
}

/// `winit` with what `attributes` ask of Windows alone.
#[cfg(target_os = "windows")]
fn with_platform_attributes(
    winit: window::WindowAttributes,
    attributes: &WindowAttributes,
) -> window::WindowAttributes {
    // Without a system frame, Windows also drops the drop shadow and edge,
    // leaving a flat rectangle that blends into what is behind it.
    let winit = winit
        .with_undecorated_shadow(!attributes.decorations)
        .with_skip_taskbar(!attributes.taskbar);
    let winit = match attributes.parent {
        Some(parent) => winit.with_owner_window(u64::from(parent.window) as isize),
        None => winit,
    };
    // Windows 11 rounds a frameless window when asked; Windows 10 ignores it.
    match attributes.rounded && !attributes.decorations {
        true => winit.with_corner_preference(CornerPreference::Round),
        false => winit,
    }
}

/// `winit` with what `attributes` ask of X11 and Wayland alone.
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
fn with_platform_attributes(
    winit: window::WindowAttributes,
    attributes: &WindowAttributes,
) -> window::WindowAttributes {
    // X11 has no request to skip the task bar that winit makes, but window
    // managers keep utility windows off it.
    let winit = match attributes.taskbar {
        true => winit,
        false => winit.with_x11_window_type(vec![WindowType::Utility]),
    };
    match &attributes.app_id {
        Some(app_id) => {
            let winit = WindowAttributesExtX11::with_name(winit, app_id, app_id);
            WindowAttributesExtWayland::with_name(winit, app_id, app_id)
        }
        None => winit,
    }
}

/// `icon` as winit takes it, or `None`, after saying why, when it refuses
/// the pixels.
fn winit_icon(icon: &IconPixels) -> Option<Icon> {
    Icon::from_rgba(icon.rgba.clone(), icon.width, icon.height)
        .map_err(|error| log::warn!("the window icon was not set: {error}"))
        .ok()
}

/// `keys` as winit names them.
#[cfg(target_os = "macos")]
fn winit_option_as_alt(keys: OptionAsAlt) -> WinitOptionAsAlt {
    match keys {
        OptionAsAlt::Both => WinitOptionAsAlt::Both,
        OptionAsAlt::Left => WinitOptionAsAlt::OnlyLeft,
        OptionAsAlt::None => WinitOptionAsAlt::None,
        OptionAsAlt::Right => WinitOptionAsAlt::OnlyRight,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::LogicalSize;

    #[test]
    fn test_attributes_reach_winit_and_the_window_opens_hidden() {
        let attributes = WindowAttributes {
            active: false,
            always_on_top: true,
            app_id: Some("app".to_owned()),
            decorations: false,
            icon: Some(IconPixels {
                height: 2,
                rgba: vec![u8::MAX; 16],
                width: 2,
            }),
            limits: SizeLimits {
                max: None,
                min: Some(LogicalSize::new(10, 20)),
                resizable: false,
            },
            maximized: true,
            option_as_alt: OptionAsAlt::None,
            parent: None,
            position: Some(LogicalPosition::new(3, 4)),
            rounded: true,
            size: LogicalSize::new(30, 40),
            taskbar: false,
            title: "t".to_owned(),
            transparent: true,
        };
        let winit = winit_attributes(&attributes);
        assert!(!winit.visible, "shown once its adapter is made");
        assert!(!winit.active && winit.maximized && winit.transparent);
        assert_eq!(winit.window_level, WindowLevel::AlwaysOnTop);
        assert_eq!(winit.title, "t");
        assert!(winit.window_icon.is_some());
        assert!(winit.position.is_some());
        assert_ne!(winit.inner_size, winit.min_inner_size);
        assert!(winit.min_inner_size.is_some());
        assert!(!winit.resizable);
        // macOS keeps the system's frame, hidden, to round the corners.
        assert_eq!(winit.decorations, cfg!(target_os = "macos"));
    }
}
