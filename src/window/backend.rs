//! The backend in use: on Linux misty's own, over Wayland or X11, whichever
//! the desktop has, or winit's with `MISTY_WINDOW=winit` in the environment;
//! on Windows and macOS winit's, or misty's own with `MISTY_WINDOW=own`; and
//! elsewhere winit's. Each type here is one of theirs, and each call is handed
//! on to it.

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use std::env;

use accesskit::TreeUpdate;
use raw_window_handle::{self, HandleError, HasDisplayHandle, HasWindowHandle};

#[cfg(target_os = "macos")]
use super::BarMenu;
#[cfg(target_os = "macos")]
use super::macos_backend;
#[cfg(target_os = "windows")]
use super::windows_backend;
use super::{
    ColorScheme, CursorIcon, DragData, DragLabel, IconPixels, LogicalPosition, LogicalSize,
    LoopHandler, Monitor, OptionAsAlt, PhysicalPosition, PhysicalSize, PopupAttributes,
    ResizeDirection, SizeLimits, SystemError, WindowAttributes, WindowId, winit_backend,
};
#[cfg(target_os = "linux")]
use super::{linux, wayland_backend, x11_backend};

// ========================================================================
// Constants
// ========================================================================

/// The environment variable that chooses the backend, and its value for the
/// one that is not the default: winit's on Linux, misty's own elsewhere.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
const BACKEND_VARIABLE: &str = "MISTY_WINDOW";
#[cfg(any(target_os = "macos", target_os = "windows"))]
const OWN_BACKEND: &str = "own";
#[cfg(target_os = "linux")]
const WINIT_BACKEND: &str = "winit";

/// The environment variables of which a Wayland desktop sets one.
#[cfg(target_os = "linux")]
const WAYLAND_VARIABLES: [&str; 2] = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"];

// ========================================================================
// Data Structures
// ========================================================================

/// An event loop, not yet running, whose proxies post `T`.
// One is made for the life of the program, so its size costs nothing.
#[allow(clippy::large_enum_variant)]
pub(crate) enum EventLoop<T: 'static> {
    #[cfg(target_os = "linux")]
    Wayland(wayland_backend::EventLoop<T>),
    #[cfg(target_os = "macos")]
    MacOs(macos_backend::EventLoop<T>),
    #[cfg(target_os = "windows")]
    Windows(windows_backend::EventLoop<T>),
    Winit(winit_backend::EventLoop<T>),
    #[cfg(target_os = "linux")]
    X11(x11_backend::EventLoop<T>),
}

/// The running event loop, lent to its handler for one call.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ActiveLoop<'a> {
    #[cfg(target_os = "linux")]
    Wayland(wayland_backend::ActiveLoop<'a>),
    #[cfg(target_os = "macos")]
    MacOs(macos_backend::ActiveLoop<'a>),
    #[cfg(target_os = "windows")]
    Windows(windows_backend::ActiveLoop<'a>),
    Winit(winit_backend::ActiveLoop<'a>),
    #[cfg(target_os = "linux")]
    X11(x11_backend::ActiveLoop<'a>),
}

/// Posts to an event loop from any thread.
#[derive(Debug)]
pub(crate) enum Proxy<T: 'static> {
    #[cfg(target_os = "linux")]
    Own(linux::Proxy<T>),
    #[cfg(target_os = "macos")]
    Own(macos_backend::Proxy<T>),
    #[cfg(target_os = "windows")]
    Own(windows_backend::Proxy<T>),
    Winit(winit_backend::Proxy<T>),
}

/// The event loop's connection to the window system, to draw through.
#[derive(Clone, Debug)]
pub(crate) enum DisplayHandle {
    #[cfg(target_os = "linux")]
    Wayland(wayland_backend::DisplayHandle),
    #[cfg(target_os = "macos")]
    MacOs(macos_backend::DisplayHandle),
    #[cfg(target_os = "windows")]
    Windows(windows_backend::DisplayHandle),
    Winit(winit_backend::DisplayHandle),
    #[cfg(target_os = "linux")]
    X11(x11_backend::DisplayHandle),
}

/// An open window, closed when dropped.
#[derive(Debug)]
pub(crate) enum Window {
    #[cfg(target_os = "linux")]
    Wayland(wayland_backend::Window),
    #[cfg(target_os = "macos")]
    MacOs(macos_backend::Window),
    #[cfg(target_os = "windows")]
    Windows(windows_backend::Window),
    Winit(winit_backend::Window),
    #[cfg(target_os = "linux")]
    X11(x11_backend::Window),
}

/// A popup open over a window, outside it where it needs to be, and closed
/// when dropped, the last opened first. Only misty's own backend has any.
#[derive(Debug)]
pub(crate) enum PopupWindow {
    #[cfg(target_os = "linux")]
    Wayland(wayland_backend::PopupWindow),
    #[cfg(target_os = "macos")]
    MacOs(macos_backend::PopupWindow),
    #[cfg(target_os = "windows")]
    Windows(windows_backend::PopupWindow),
    #[cfg(target_os = "linux")]
    X11(x11_backend::PopupWindow),
}

/// The surface of a drag's label, off the screen once the drag ended and
/// closed when dropped. Only misty's own backend has any.
#[derive(Debug)]
pub(crate) enum DragIcon {
    #[cfg(target_os = "linux")]
    Wayland(wayland_backend::DragIcon),
    #[cfg(target_os = "macos")]
    MacOs(macos_backend::DragIcon),
    #[cfg(target_os = "windows")]
    Windows(windows_backend::DragIcon),
    #[cfg(target_os = "linux")]
    X11(x11_backend::DragIcon),
}

/// Shows one window's accessibility tree to assistive technologies.
pub(crate) enum AccessAdapter {
    #[cfg(target_os = "linux")]
    Own(linux::AccessAdapter),
    #[cfg(target_os = "macos")]
    Own(macos_backend::AccessAdapter),
    #[cfg(target_os = "windows")]
    Own(windows_backend::AccessAdapter),
    Winit(winit_backend::AccessAdapter),
}

/// A window event as the window system gave it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RawEvent<'a> {
    #[cfg(target_os = "linux")]
    Own(linux::RawEvent<'a>),
    #[cfg(target_os = "macos")]
    Own(macos_backend::RawEvent<'a>),
    #[cfg(target_os = "windows")]
    Own(windows_backend::RawEvent<'a>),
    Winit(winit_backend::RawEvent<'a>),
}

/// What `$body` makes of the backend's own value inside `$of`, a value of
/// the type `$type`.
macro_rules! inner {
    ($type:ident, $of:expr, $inner:ident => $body:expr) => {
        match $of {
            #[cfg(target_os = "linux")]
            $type::Wayland($inner) => $body,
            #[cfg(target_os = "macos")]
            $type::MacOs($inner) => $body,
            #[cfg(target_os = "windows")]
            $type::Windows($inner) => $body,
            $type::Winit($inner) => $body,
            #[cfg(target_os = "linux")]
            $type::X11($inner) => $body,
        }
    };
}

// ========================================================================
// EventLoop Implementations
// ========================================================================

impl<T: Send + 'static> EventLoop<T> {
    /// An event loop; one for the life of the program, made on its main
    /// thread.
    pub(crate) fn new() -> Result<Self, SystemError> {
        #[cfg(target_os = "linux")]
        if env::var_os(BACKEND_VARIABLE).is_none_or(|name| name != WINIT_BACKEND) {
            return Ok(match is_on_wayland() {
                true => Self::Wayland(wayland_backend::EventLoop::new()?),
                false => Self::X11(x11_backend::EventLoop::new()?),
            });
        }
        #[cfg(target_os = "macos")]
        if env::var_os(BACKEND_VARIABLE).is_some_and(|name| name == OWN_BACKEND) {
            return Ok(Self::MacOs(macos_backend::EventLoop::new()?));
        }
        #[cfg(target_os = "windows")]
        if env::var_os(BACKEND_VARIABLE).is_some_and(|name| name == OWN_BACKEND) {
            return Ok(Self::Windows(windows_backend::EventLoop::new()?));
        }
        Ok(Self::Winit(winit_backend::EventLoop::new()?))
    }

    /// A proxy posting to this loop.
    pub(crate) fn proxy(&self) -> Proxy<T> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Wayland(event_loop) => Proxy::Own(event_loop.proxy()),
            #[cfg(target_os = "macos")]
            Self::MacOs(event_loop) => Proxy::Own(event_loop.proxy()),
            #[cfg(target_os = "windows")]
            Self::Windows(event_loop) => Proxy::Own(event_loop.proxy()),
            Self::Winit(event_loop) => Proxy::Winit(event_loop.proxy()),
            #[cfg(target_os = "linux")]
            Self::X11(event_loop) => Proxy::Own(event_loop.proxy()),
        }
    }

    /// Runs until the handler has it exit.
    pub(crate) fn run(self, handler: &mut impl LoopHandler<T>) -> Result<(), SystemError> {
        inner!(Self, self, event_loop => event_loop.run(handler))
    }
}

// ========================================================================
// ActiveLoop Implementations
// ========================================================================

impl ActiveLoop<'_> {
    /// Opens a window with `attributes`, hidden.
    pub(crate) fn create_window(
        self,
        attributes: &WindowAttributes,
    ) -> Result<Window, SystemError> {
        Ok(match self {
            #[cfg(target_os = "linux")]
            Self::Wayland(event_loop) => Window::Wayland(event_loop.create_window(attributes)?),
            #[cfg(target_os = "macos")]
            Self::MacOs(event_loop) => Window::MacOs(event_loop.create_window(attributes)?),
            #[cfg(target_os = "windows")]
            Self::Windows(event_loop) => Window::Windows(event_loop.create_window(attributes)?),
            Self::Winit(event_loop) => Window::Winit(event_loop.create_window(attributes)?),
            #[cfg(target_os = "linux")]
            Self::X11(event_loop) => Window::X11(event_loop.create_window(attributes)?),
        })
    }

    /// The connection to the window system.
    pub(crate) fn display(self) -> DisplayHandle {
        match self {
            #[cfg(target_os = "linux")]
            Self::Wayland(event_loop) => DisplayHandle::Wayland(event_loop.display()),
            #[cfg(target_os = "macos")]
            Self::MacOs(event_loop) => DisplayHandle::MacOs(event_loop.display()),
            #[cfg(target_os = "windows")]
            Self::Windows(event_loop) => DisplayHandle::Windows(event_loop.display()),
            Self::Winit(event_loop) => DisplayHandle::Winit(event_loop.display()),
            #[cfg(target_os = "linux")]
            Self::X11(event_loop) => DisplayHandle::X11(event_loop.display()),
        }
    }

    /// Has the loop end after this call.
    pub(crate) fn exit(self) {
        inner!(Self, self, event_loop => event_loop.exit());
    }

    /// The displays there are now.
    pub(crate) fn monitors(self) -> Vec<Monitor> {
        inner!(Self, self, event_loop => event_loop.monitors())
    }

    /// Whether [`ActiveLoop::set_menu_bar`] shows anything.
    #[cfg(target_os = "macos")]
    pub(crate) fn has_menu_bar(self) -> bool {
        match self {
            Self::MacOs(_) => true,
            Self::Winit(_) => false,
        }
    }

    /// Shows `menus` in the system's menu bar, after the app's own menu.
    #[cfg(target_os = "macos")]
    pub(crate) fn set_menu_bar(self, menus: &[BarMenu]) {
        match self {
            Self::MacOs(event_loop) => event_loop.set_menu_bar(menus),
            Self::Winit(_) => log::debug!("no menu bar is shown here: {menus:?}"),
        }
    }

    /// Whether [`ActiveLoop::drag_out`] can take anything to other apps.
    pub(crate) fn drags_out(self) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Self::Wayland(_) | Self::X11(_) => true,
            #[cfg(target_os = "macos")]
            Self::MacOs(_) => true,
            #[cfg(target_os = "windows")]
            Self::Windows(_) => true,
            Self::Winit(_) => false,
        }
    }

    /// Has the press held on `window` drag `data` to other apps, and gives
    /// the surface of `label`, to be drawn to while the drag lasts. `window`
    /// hears the button's release at once, and of files as of any others
    /// while they are over it.
    pub(crate) fn drag_out(
        self,
        window: &Window,
        data: &DragData,
        label: &DragLabel,
    ) -> Option<DragIcon> {
        match (self, window) {
            #[cfg(target_os = "linux")]
            (Self::Wayland(event_loop), Window::Wayland(window)) => event_loop
                .drag_out(window, data, label)
                .map(DragIcon::Wayland),
            #[cfg(target_os = "linux")]
            (Self::X11(event_loop), Window::X11(window)) => {
                event_loop.drag_out(window, data, label).map(DragIcon::X11)
            }
            #[cfg(target_os = "macos")]
            (Self::MacOs(event_loop), Window::MacOs(window)) => event_loop
                .drag_out(window, data, label)
                .map(DragIcon::MacOs),
            #[cfg(target_os = "windows")]
            (Self::Windows(event_loop), Window::Windows(window)) => event_loop
                .drag_out(window, data, label)
                .map(DragIcon::Windows),
            _ => {
                log::debug!("nothing is dragged from here: {data:?}, {label:?}");
                None
            }
        }
    }

    /// Whether [`ActiveLoop::open_popup`] can open any.
    pub(crate) fn opens_popups(self) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Self::Wayland(_) | Self::X11(_) => true,
            #[cfg(target_os = "macos")]
            Self::MacOs(_) => true,
            #[cfg(target_os = "windows")]
            Self::Windows(_) => true,
            Self::Winit(_) => false,
        }
    }

    /// Opens a popup with `attributes` over `parent`, whose pointer and
    /// touch input comes as the parent's, in the parent's coordinates. It
    /// shows with its first frame and leaves the keyboard where it is.
    pub(crate) fn open_popup(
        self,
        parent: &Window,
        attributes: &PopupAttributes,
    ) -> Result<PopupWindow, SystemError> {
        match (self, parent) {
            #[cfg(target_os = "linux")]
            (Self::Wayland(event_loop), Window::Wayland(parent)) => Ok(PopupWindow::Wayland(
                event_loop.open_popup(parent, attributes)?,
            )),
            #[cfg(target_os = "linux")]
            (Self::X11(event_loop), Window::X11(parent)) => {
                Ok(PopupWindow::X11(event_loop.open_popup(parent, attributes)?))
            }
            #[cfg(target_os = "macos")]
            (Self::MacOs(event_loop), Window::MacOs(parent)) => Ok(PopupWindow::MacOs(
                event_loop.open_popup(parent, attributes),
            )),
            #[cfg(target_os = "windows")]
            (Self::Windows(event_loop), Window::Windows(parent)) => Ok(PopupWindow::Windows(
                event_loop.open_popup(parent, attributes)?,
            )),
            _ => Err(format!("no popup is open here ({attributes:?})").into()),
        }
    }

    /// Moves and sizes `popup`, open over `parent`, as `attributes` now say,
    /// or says that the window system cannot, and it is to be opened anew.
    pub(crate) fn move_popup(
        self,
        popup: &PopupWindow,
        parent: &Window,
        attributes: &PopupAttributes,
    ) -> Result<bool, SystemError> {
        match (self, popup, parent) {
            // Not every compositor can move one, so none is asked to.
            #[cfg(target_os = "linux")]
            (Self::Wayland(_), PopupWindow::Wayland(_), Window::Wayland(_)) => Ok(false),
            #[cfg(target_os = "linux")]
            (Self::X11(event_loop), PopupWindow::X11(popup), Window::X11(parent)) => {
                event_loop.move_popup(popup, parent, attributes)?;
                Ok(true)
            }
            #[cfg(target_os = "macos")]
            (Self::MacOs(event_loop), PopupWindow::MacOs(popup), Window::MacOs(parent)) => {
                event_loop.move_popup(popup, parent, attributes);
                Ok(true)
            }
            #[cfg(target_os = "windows")]
            (Self::Windows(event_loop), PopupWindow::Windows(popup), Window::Windows(parent)) => {
                event_loop.move_popup(popup, parent, attributes);
                Ok(true)
            }
            _ => Err(format!("no popup is open here ({attributes:?})").into()),
        }
    }
}

// ========================================================================
// Proxy Implementations
// ========================================================================

impl<T: 'static> Proxy<T> {
    /// Posts `posted`, waking the loop; it comes back once the loop has
    /// ended.
    pub(crate) fn send(&self, posted: T) -> Result<(), T> {
        match self {
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            Self::Own(proxy) => proxy.send(posted),
            Self::Winit(proxy) => proxy.send(posted),
        }
    }
}

impl<T: 'static> Clone for Proxy<T> {
    fn clone(&self) -> Self {
        match self {
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            Self::Own(proxy) => Self::Own(proxy.clone()),
            Self::Winit(proxy) => Self::Winit(proxy.clone()),
        }
    }
}

// ========================================================================
// DisplayHandle Implementations
// ========================================================================

impl HasDisplayHandle for DisplayHandle {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, HandleError> {
        inner!(Self, self, display => display.display_handle())
    }
}

// ========================================================================
// Window Implementations
// ========================================================================

impl Window {
    // --------------------------------------------------------------------
    // What it is
    // --------------------------------------------------------------------

    /// Its light or dark frame, where the system says.
    pub(crate) fn color_scheme(&self) -> Option<ColorScheme> {
        inner!(Self, self, window => window.color_scheme())
    }

    /// Whether a popup can open over it by now.
    pub(crate) fn takes_popups(&self) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Self::Wayland(_) => true,
            #[cfg(target_os = "macos")]
            Self::MacOs(window) => window.is_on_screen(),
            #[cfg(target_os = "windows")]
            Self::Windows(window) => window.is_on_screen(),
            Self::Winit(_) => false,
            #[cfg(target_os = "linux")]
            Self::X11(window) => window.is_on_screen(),
        }
    }

    /// Whether it has the keyboard.
    pub(crate) fn has_focus(&self) -> bool {
        inner!(Self, self, window => window.has_focus())
    }

    /// Its name.
    pub(crate) fn id(&self) -> WindowId {
        inner!(Self, self, window => window.id())
    }

    /// Its size without the frame.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        inner!(Self, self, window => window.inner_size())
    }

    /// Whether it fills the screen, covering the task bar.
    pub(crate) fn is_fullscreen(&self) -> bool {
        inner!(Self, self, window => window.is_fullscreen())
    }

    /// Whether it fills the desktop.
    pub(crate) fn is_maximized(&self) -> bool {
        inner!(Self, self, window => window.is_maximized())
    }

    /// Where its outer top left corner is, or `None` where the system does
    /// not say.
    pub(crate) fn outer_position(&self) -> Option<PhysicalPosition<i32>> {
        inner!(Self, self, window => window.outer_position())
    }

    /// Its physical pixels per logical pixel.
    pub(crate) fn scale_factor(&self) -> f64 {
        inner!(Self, self, window => window.scale_factor())
    }

    /// Its id on the X server, or `None` on Wayland.
    #[cfg(all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    ))]
    pub(crate) fn x11_id(&self) -> Option<u32> {
        inner!(Self, self, window => window.x11_id())
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// Tells the system a frame is about to be presented.
    pub(crate) fn pre_present_notify(&self) {
        inner!(Self, self, window => window.pre_present_notify());
    }

    /// Asks for an event to draw it.
    pub(crate) fn request_redraw(&self) {
        inner!(Self, self, window => window.request_redraw());
    }

    // --------------------------------------------------------------------
    // What is asked of it
    // --------------------------------------------------------------------

    /// Lets the user move it with the pointer, whose button is down. Does
    /// nothing when none is, or where the system cannot.
    pub(crate) fn drag(&self) {
        inner!(Self, self, window => window.drag());
    }

    /// Lets the user resize it from `edge`, as [`Window::drag`] moves it.
    pub(crate) fn drag_resize(&self, edge: ResizeDirection) {
        inner!(Self, self, window => window.drag_resize(edge));
    }

    /// Raises it and gives it the keyboard.
    pub(crate) fn focus(&self) {
        inner!(Self, self, window => window.focus());
    }

    /// Keeps the screen lit and unlocked while it shows, or no longer, where
    /// the system has windows ask for that.
    pub(crate) fn keep_awake(&self, awake: bool) {
        inner!(Self, self, window => window.keep_awake(awake));
    }

    /// Minimizes it.
    pub(crate) fn minimize(&self) {
        inner!(Self, self, window => window.minimize());
    }

    /// Has the desktop point the user to it, until they turn to it.
    pub(crate) fn request_attention(&self) {
        inner!(Self, self, window => window.request_attention());
    }

    /// Gives it `size` without the frame, but not while it fills the desktop
    /// or the screen.
    pub(crate) fn resize(&self, size: LogicalSize<u32>) {
        inner!(Self, self, window => window.resize(size));
    }

    /// Whether it stays above other windows.
    pub(crate) fn set_always_on_top(&self, on_top: bool) {
        inner!(Self, self, window => window.set_always_on_top(on_top));
    }

    /// Shows the pointer over it as `cursor`.
    pub(crate) fn set_cursor(&self, cursor: CursorIcon) {
        inner!(Self, self, window => window.set_cursor(cursor));
    }

    /// Fills the screen with it, or puts it back.
    pub(crate) fn set_fullscreen(&self, fullscreen: bool) {
        inner!(Self, self, window => window.set_fullscreen(fullscreen));
    }

    /// Shows `icon` for it, or the system's default.
    pub(crate) fn set_icon(&self, icon: Option<&IconPixels>) {
        inner!(Self, self, window => window.set_icon(icon));
    }

    /// Lets an input method compose in it, or passes keys through.
    pub(crate) fn set_ime_allowed(&self, allowed: bool) {
        inner!(Self, self, window => window.set_ime_allowed(allowed));
    }

    /// Has an input method keep its candidates beside the area of `size` at
    /// `position`.
    pub(crate) fn set_ime_area(&self, position: PhysicalPosition<f32>, size: PhysicalSize<f32>) {
        inner!(Self, self, window => window.set_ime_area(position, size));
    }

    /// Fills the desktop with it, or puts it back.
    pub(crate) fn set_maximized(&self, maximized: bool) {
        inner!(Self, self, window => window.set_maximized(maximized));
    }

    /// Has the user resize it within `limits` only.
    pub(crate) fn set_limits(&self, limits: SizeLimits) {
        inner!(Self, self, window => window.set_limits(limits));
    }

    /// Makes the Option keys `keys` names act as Alt; only macOS has them.
    pub(crate) fn set_option_as_alt(&self, keys: OptionAsAlt) {
        inner!(Self, self, window => window.set_option_as_alt(keys));
    }

    /// Moves its outer top left corner to `position` on the desktop.
    pub(crate) fn set_position(&self, position: LogicalPosition<i32>) {
        inner!(Self, self, window => window.set_position(position));
    }

    /// Has the title bar the backend draws, if it does, follow `scheme`.
    pub(crate) fn set_scheme(&self, scheme: ColorScheme) {
        inner!(Self, self, window => window.set_scheme(scheme));
    }

    /// Names it `title`.
    pub(crate) fn set_title(&self, title: &str) {
        inner!(Self, self, window => window.set_title(title));
    }

    /// Whether what is left transparent shows the desktop.
    pub(crate) fn set_transparent(&self, transparent: bool) {
        inner!(Self, self, window => window.set_transparent(transparent));
    }

    /// Shows it or hides it.
    pub(crate) fn set_visible(&self, visible: bool) {
        inner!(Self, self, window => window.set_visible(visible));
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, HandleError> {
        inner!(Self, self, window => window.display_handle())
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, HandleError> {
        inner!(Self, self, window => window.window_handle())
    }
}

// ========================================================================
// PopupWindow Implementations
// ========================================================================

/// What `$body` makes of the backend's own popup inside `$of`.
macro_rules! inner_popup {
    ($of:expr, $inner:ident => $body:expr) => {
        match *$of {
            #[cfg(target_os = "linux")]
            PopupWindow::Wayland(ref $inner) => $body,
            #[cfg(target_os = "macos")]
            PopupWindow::MacOs(ref $inner) => $body,
            #[cfg(target_os = "windows")]
            PopupWindow::Windows(ref $inner) => $body,
            #[cfg(target_os = "linux")]
            PopupWindow::X11(ref $inner) => $body,
        }
    };
}

impl PopupWindow {
    /// Its size.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        inner_popup!(self, popup => popup.inner_size())
    }

    /// How far what is drawn goes past it on every side, for its shadow;
    /// nothing where the window system shows no transparent parts.
    pub(crate) fn margin(&self) -> u32 {
        inner_popup!(self, popup => popup.margin())
    }

    /// Its size with the margin around it, which is what is drawn to.
    pub(crate) fn surface_size(&self) -> PhysicalSize<u32> {
        inner_popup!(self, popup => popup.surface_size())
    }

    /// Whether the window system still shows it.
    pub(crate) fn is_open(&self) -> bool {
        inner_popup!(self, popup => popup.is_open())
    }

    /// Where its top left corner is in the window it belongs to.
    pub(crate) fn position(&self) -> PhysicalPosition<i32> {
        inner_popup!(self, popup => popup.position())
    }

    /// Shows it, now that it has something to show.
    pub(crate) fn show(&self) {
        match *self {
            // Theirs are see-through until something is drawn on them.
            #[cfg(target_os = "linux")]
            Self::Wayland(_) | Self::X11(_) => {}
            #[cfg(target_os = "macos")]
            Self::MacOs(_) => {}
            #[cfg(target_os = "windows")]
            Self::Windows(ref popup) => popup.show(),
        }
    }
}

impl HasDisplayHandle for PopupWindow {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, HandleError> {
        inner_popup!(self, popup => popup.display_handle())
    }
}

impl HasWindowHandle for PopupWindow {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, HandleError> {
        inner_popup!(self, popup => popup.window_handle())
    }
}

// ========================================================================
// DragIcon Implementations
// ========================================================================

/// What `$body` makes of the backend's own label inside `$of`.
macro_rules! inner_icon {
    ($of:expr, $inner:ident => $body:expr) => {
        match *$of {
            #[cfg(target_os = "linux")]
            DragIcon::Wayland(ref $inner) => $body,
            #[cfg(target_os = "macos")]
            DragIcon::MacOs(ref $inner) => $body,
            #[cfg(target_os = "windows")]
            DragIcon::Windows(ref $inner) => $body,
            #[cfg(target_os = "linux")]
            DragIcon::X11(ref $inner) => $body,
        }
    };
}

impl DragIcon {
    /// The part of the label it shows, from the pointer.
    pub(crate) fn area(&self) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
        inner_icon!(self, icon => icon.area())
    }

    /// Whether the drag has ended.
    pub(crate) fn is_over(&self) -> bool {
        inner_icon!(self, icon => icon.is_over())
    }

    /// Whether what was drawn on it stays, so it needs drawing only once.
    pub(crate) fn keeps_picture(&self) -> bool {
        inner_icon!(self, icon => icon.keeps_picture())
    }
}

impl HasDisplayHandle for DragIcon {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, HandleError> {
        inner_icon!(self, icon => icon.display_handle())
    }
}

impl HasWindowHandle for DragIcon {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, HandleError> {
        inner_icon!(self, icon => icon.window_handle())
    }
}

// ========================================================================
// AccessAdapter Implementations
// ========================================================================

impl AccessAdapter {
    /// The adapter of `window`, which must not have been shown yet; what is
    /// asked of the window comes through the loop of `proxy`. All three are
    /// of one backend, the one the loop was made with.
    pub(crate) fn new<T: Send + 'static>(
        event_loop: ActiveLoop<'_>,
        window: &Window,
        proxy: &Proxy<T>,
    ) -> Self {
        match (event_loop, window, proxy) {
            #[cfg(target_os = "linux")]
            (ActiveLoop::Wayland(_) | ActiveLoop::X11(_), window, Proxy::Own(proxy)) => {
                Self::Own(linux::AccessAdapter::new(window.id(), proxy))
            }
            #[cfg(target_os = "macos")]
            (ActiveLoop::MacOs(_), Window::MacOs(window), Proxy::Own(proxy)) => {
                Self::Own(macos_backend::AccessAdapter::new(window, proxy))
            }
            #[cfg(target_os = "windows")]
            (ActiveLoop::Windows(_), Window::Windows(window), Proxy::Own(proxy)) => {
                Self::Own(windows_backend::AccessAdapter::new(window, proxy))
            }
            (ActiveLoop::Winit(event_loop), Window::Winit(window), Proxy::Winit(proxy)) => {
                Self::Winit(winit_backend::AccessAdapter::new(event_loop, window, proxy))
            }
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            _ => unreachable!("a loop, its windows, and its proxies are of one backend"),
        }
    }

    /// Follows `event`, which happened to its `window`.
    pub(crate) fn follow(&mut self, window: &Window, event: RawEvent<'_>) {
        match (self, window, event) {
            #[cfg(target_os = "linux")]
            (Self::Own(adapter), window, RawEvent::Own(event)) => {
                adapter.follow(event);
                if let Window::X11(window) = window {
                    adapter.follow_bounds(event, || window.bounds());
                }
            }
            #[cfg(target_os = "macos")]
            (Self::Own(adapter), _, RawEvent::Own(event)) => adapter.follow(event),
            #[cfg(target_os = "windows")]
            (Self::Own(adapter), _, RawEvent::Own(event)) => adapter.follow(event),
            (Self::Winit(adapter), Window::Winit(window), RawEvent::Winit(event)) => {
                adapter.follow(window, event);
            }
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            _ => unreachable!("a window, its adapter, and its events are of one backend"),
        }
    }

    /// Sends the tree `update` makes, if anything listens.
    pub(crate) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        match self {
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            Self::Own(adapter) => adapter.update_if_active(update),
            Self::Winit(adapter) => adapter.update_if_active(update),
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Whether the desktop runs on Wayland, which it says in the environment,
/// rather than on X11.
#[cfg(target_os = "linux")]
fn is_on_wayland() -> bool {
    let is_set = |variable| env::var_os(variable).is_some_and(|value| !value.is_empty());
    WAYLAND_VARIABLES.into_iter().any(is_set)
}
