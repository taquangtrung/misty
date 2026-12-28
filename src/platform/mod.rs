//! The layer above `base`: what talks to the operating system and the event
//! loop without drawing or knowing about widgets: the user's
//! [`appearance`] settings, keeping the screen [`awake`], the [`clipboard`], whether the desktop
//! [`compositor`] blends windows,
//! [`error`]s, window [`resize`] edges, the [`waker`] other threads post
//! through, the pool of background [`jobs`] that posts through it, keyed
//! [`deadlines`], the [`schedule`] of redraws, opening a window without
//! the keyboard ([`focus`]), and each window's [`window_id`].

pub(crate) mod appearance;
pub(crate) mod awake;
pub(crate) mod clipboard;
pub(crate) mod compositor;
pub(crate) mod deadlines;
pub(crate) mod error;
pub(crate) mod focus;
pub(crate) mod jobs;
pub(crate) mod resize;
pub(crate) mod schedule;
pub(crate) mod waker;
pub(crate) mod window_group;
pub(crate) mod window_id;
