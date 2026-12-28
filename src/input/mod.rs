//! What the user did, as misty sees it: the [`event`]s the runtime reads
//! from the window system (its keys turned into misty's in `window_keys`,
//! its touches into the pointer's in `touch`), and the [`click`] counting
//! that tells a double click.

pub(crate) mod click;
pub(crate) mod event;
mod touch;
pub(crate) mod window_keys;
