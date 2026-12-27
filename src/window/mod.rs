//! The window system as misty sees it: an event loop, its windows, and the
//! events they get, in types of this layer's own. What speaks to the system
//! is a backend, a folder of its own here; `backend` picks the one in use.
//! This layer imports nothing from the rest of misty, so it can become a
//! crate of its own.
//!
//! A backend provides [`EventLoop`], [`ActiveLoop`], [`Proxy`],
//! [`DisplayHandle`], [`Window`], [`PopupWindow`] where it has popups,
//! [`AccessAdapter`], and [`RawEvent`], and calls a [`LoopHandler`].

mod attributes;
mod backend;
mod event;
mod handler;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos_backend;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod mailbox;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod popup_place;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod turns;
mod uri_list;
#[cfg(target_os = "linux")]
mod wayland_backend;
#[cfg(target_os = "windows")]
mod windows_backend;
mod winit_backend;
#[cfg(target_os = "linux")]
mod x11_backend;

pub(crate) use attributes::{
    ColorScheme, DragData, DragLabel, IconPixels, Monitor, OptionAsAlt, PopupAttributes, PopupEdge,
    ResizeDirection, SystemError, WindowAttributes,
};
pub(crate) use backend::{
    AccessAdapter, ActiveLoop, DisplayHandle, DragIcon, EventLoop, PopupWindow, Proxy, RawEvent,
    Window,
};
pub(crate) use event::{
    AccessRequest, ImeEvent, KeyEvent, KeyName, Modifiers, PointerButton, Touch, TouchPhase,
    WheelDelta, WindowEvent, WindowId,
};
pub(crate) use handler::LoopHandler;
#[cfg(target_os = "linux")]
pub(crate) use uri_list::format_uri_list;
pub(crate) use uri_list::parse_uri_list;

// Types from small crates of their own (`dpi` and `cursor-icon`), which any
// backend can use, reached through winit while it brings them in.
pub(crate) use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
pub(crate) use winit::window::CursorIcon;
