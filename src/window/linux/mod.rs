//! What misty's own backends for the Linux desktop, over Wayland and over
//! X11, have in common.

mod access;
mod drag_data;
mod keyboard;
mod mailbox;
mod pinch;

pub(crate) use access::{AccessAdapter, RawEvent};
pub(super) use drag_data::kind_wanted;
pub(super) use keyboard::Keyboard;
pub(crate) use mailbox::Proxy;
pub(super) use mailbox::{Mailbox, Posted, sleep};
pub(super) use pinch::Pinch;
