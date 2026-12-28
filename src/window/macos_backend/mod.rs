//! Windows over AppKit, whose classes misty's own extend. What AppKit calls
//! them with goes to the event loop's queue, as plain events.

mod access;
#[allow(unsafe_code)]
mod app;
mod desktop;
mod drag;
mod drag_icon;
mod event_loop;
mod keyboard;
#[allow(unsafe_code)]
mod menu;
#[allow(unsafe_code)]
mod pasteboard;
mod pointer;
mod popup;
mod text_input;
#[allow(unsafe_code)]
mod view;
mod window;
#[allow(unsafe_code)]
mod window_class;

pub(crate) use super::mailbox::Proxy;
pub(crate) use access::{AccessAdapter, RawEvent};
pub(crate) use drag_icon::DragIcon;
pub(crate) use event_loop::{ActiveLoop, DisplayHandle, EventLoop};
pub(crate) use popup::PopupWindow;
pub(crate) use window::Window;
