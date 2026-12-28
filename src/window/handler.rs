//! What an event loop calls.

use std::time::Instant;

use super::{AccessRequest, ActiveLoop, RawEvent, WindowEvent, WindowId};

// ========================================================================
// Traits
// ========================================================================

/// Takes what an event loop has to tell, `T` being what its proxies post.
/// Every call comes on the thread the loop runs on.
pub(crate) trait LoopHandler<T> {
    /// The loop runs, so windows can be opened.
    fn resumed(&mut self, event_loop: ActiveLoop<'_>);

    /// A proxy posted `posted`.
    fn posted(&mut self, event_loop: ActiveLoop<'_>, posted: T);

    /// An assistive technology asked `request` of `window`.
    fn access_requested(
        &mut self,
        event_loop: ActiveLoop<'_>,
        window: WindowId,
        request: AccessRequest,
    );

    /// The user chose the item at `index` from the menu bar, counted over
    /// all the menus given for it.
    #[cfg(target_os = "macos")]
    fn menu_chosen(&mut self, event_loop: ActiveLoop<'_>, index: usize);

    /// The user logs out or turns the computer off, which waits for this to
    /// return. The other systems tell it apart from their windows.
    #[cfg(target_os = "macos")]
    fn session_ending(&mut self, event_loop: ActiveLoop<'_>);

    /// `event` happened to `window`; `raw` is the same event for the
    /// window's accessibility adapter.
    fn window_event(
        &mut self,
        event_loop: ActiveLoop<'_>,
        window: WindowId,
        event: &WindowEvent,
        raw: RawEvent<'_>,
    );

    /// Everything that happened was told, and the loop is about to sleep:
    /// until the time returned, or until the next event.
    fn about_to_wait(&mut self, event_loop: ActiveLoop<'_>) -> Option<Instant>;
}
