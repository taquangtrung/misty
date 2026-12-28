//! The layer above `base`: what talks to the operating system and the event
//! loop without drawing or knowing about widgets: the user's
//! [`appearance`] settings, keeping the screen [`awake`], the end
//! of the user's [`session`], the language and region the system is set to, the [`clipboard`], whether the desktop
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
#[cfg(feature = "locale")]
pub(crate) mod locale;
#[cfg(feature = "print")]
pub(crate) mod print;
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
pub(crate) mod program;
pub(crate) mod resize;
pub(crate) mod schedule;
pub(crate) mod session;
pub(crate) mod waker;
pub(crate) mod window_group;
pub(crate) mod window_id;
