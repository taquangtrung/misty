//! The window system as misty sees it: an event loop, its windows, and the
//! events they get, in types of this layer's own. What speaks to the system
//! is a backend, a folder here that nothing outside it names; the backend in
//! use is chosen below. This layer imports nothing from the rest of misty,
//! so it can become a crate of its own.
//!
//! A backend provides [`EventLoop`], [`ActiveLoop`], [`Proxy`],
//! [`DisplayHandle`], [`Window`], [`AccessAdapter`], and [`RawEvent`], and
//! calls a [`LoopHandler`].

mod attributes;
mod event;
mod handler;
mod winit_backend;

// The backend in use.
use winit_backend as backend;

pub(crate) use attributes::{
    ColorScheme, IconPixels, Monitor, OptionAsAlt, ResizeDirection, SystemError, WindowAttributes,
};
pub(crate) use backend::{
    AccessAdapter, ActiveLoop, DisplayHandle, EventLoop, Proxy, RawEvent, Window,
};
pub(crate) use event::{
    AccessRequest, ImeEvent, KeyEvent, KeyName, Modifiers, PointerButton, Touch, TouchPhase,
    WheelDelta, WindowEvent, WindowId,
};
pub(crate) use handler::LoopHandler;

// Types from small crates of their own (`dpi` and `cursor-icon`), which any
// backend can use, reached through winit while it brings them in.
pub(crate) use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
pub(crate) use winit::window::CursorIcon;
