//! misty's own backend, over X11: the default on Linux where the desktop is
//! not Wayland.
//!
//! The events come over a connection of their own. The GPU's driver gets a
//! second one, as it reads what comes over its connection on threads of its
//! own, and an event it took in would wait there until the next.

mod drag;
mod drag_icon;
mod drag_out;
mod event_loop;
mod outline;
mod popup;
mod scroll;
mod server;
mod settings;
mod state;
mod text_input;
mod window;

pub(crate) use drag_icon::DragIcon;
pub(crate) use event_loop::{ActiveLoop, EventLoop};
pub(crate) use popup::PopupWindow;
pub(crate) use server::DisplayHandle;
pub(crate) use window::Window;
