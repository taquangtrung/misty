//! The backend over winit, with AccessKit's adapter for it: the only code
//! that names either.

mod access;
mod event;
mod event_loop;
mod keys;
mod window;

pub(crate) use access::AccessAdapter;
pub(crate) use event::RawEvent;
pub(crate) use event_loop::{ActiveLoop, DisplayHandle, EventLoop, Proxy};
pub(crate) use window::Window;
