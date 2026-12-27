//! misty's own backend, over Wayland: the default on Linux where the desktop
//! is Wayland.
//!
//! Not there yet: touch on the title bar misty draws where the compositor
//! draws none (GNOME, Weston). Wayland itself has no window positions, and
//! no window icons that compositors widely support.

mod drag;
mod event_loop;
mod pinch;
mod popup;
mod raising;
mod state;
mod text_input;
mod title_bar;
mod window;

pub(crate) use event_loop::{ActiveLoop, DisplayHandle, EventLoop};
pub(crate) use popup::PopupWindow;
pub(crate) use window::Window;
