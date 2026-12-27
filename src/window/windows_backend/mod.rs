//! Windows over the Win32 API. Every call into the system goes through
//! `system`, whose functions are safe to call; the rest is plain code.

mod access;
mod drag;
mod drag_icon;
mod event_loop;
mod keyboard;
mod mailbox;
mod pointer;
mod popup;
mod procedure;
#[allow(unsafe_code)]
mod system;
mod text_input;
mod window;

pub(crate) use access::{AccessAdapter, RawEvent};
pub(crate) use drag_icon::DragIcon;
pub(crate) use event_loop::{ActiveLoop, DisplayHandle, EventLoop};
pub(crate) use mailbox::Proxy;
pub(crate) use popup::PopupWindow;
pub(crate) use window::Window;
