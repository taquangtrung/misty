//! misty's own backend, over Wayland. Experimental: it is here to be
//! compared with winit's.
//!
//! Not there yet: files dragged in, a title bar where the
//! compositor draws none (GNOME, Weston), and giving a window the keyboard.
//! Wayland itself has no window positions, and
//! no window icons that compositors widely support.

mod access;
mod event_loop;
mod keyboard;
mod popup;
mod state;
mod text_input;
mod window;

pub(crate) use access::{AccessAdapter, RawEvent};
pub(crate) use event_loop::{ActiveLoop, DisplayHandle, EventLoop, Proxy};
pub(crate) use popup::PopupWindow;
pub(crate) use window::Window;
