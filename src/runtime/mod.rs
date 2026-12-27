//! The top layer: the [`event_loop`] that opens windows, reads their
//! events into inputs, calls the app (each call [`guard`]ed against
//! panics and [`watchdog`]ed against hangs), and draws its frames, what a
//! development watcher's restart keeps of the window ([`restart`]), its
//! [`popups`] outside it, the label of a drag out of it
//! ([`drag_label`]), and the runner of an app described by a view ([`tree`]).

mod drag_label;
pub(crate) mod event_loop;
pub(crate) mod guard;
mod popups;
pub(crate) mod restart;
pub(crate) mod tree;
pub(crate) mod watchdog;
