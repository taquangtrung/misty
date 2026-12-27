//! Accessibility over AccessKit's adapter for Windows, which listens in on
//! the messages of its window.

use accesskit::TreeUpdate;
use accesskit_windows::SubclassingAdapter;

use super::super::WindowEvent;
use super::super::mailbox::Asker;
use super::{Proxy, Window};

// ========================================================================
// Data Structures
// ========================================================================

/// Shows one window's accessibility tree to assistive technologies.
pub(crate) struct AccessAdapter(SubclassingAdapter);

/// A window event; this backend has none but the layer's own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RawEvent<'a>(pub(super) &'a WindowEvent);

// ========================================================================
// AccessAdapter Implementations
// ========================================================================

impl AccessAdapter {
    /// The adapter of `window`, which must not have been shown yet; what is
    /// asked of the window comes through the loop of `proxy`.
    pub(crate) fn new<T: Send + 'static>(window: &Window, proxy: &Proxy<T>) -> Self {
        let asker = || Asker::new(window.id(), proxy);
        Self(SubclassingAdapter::new(
            window.0.handle.raw(),
            asker(),
            asker(),
        ))
    }

    /// The adapter hears for itself what happens to its window.
    pub(crate) fn follow(&mut self, event: RawEvent<'_>) {
        log::trace!("{:?}", event.0);
    }

    /// Sends the tree `update` makes, if anything listens.
    pub(crate) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        if let Some(events) = self.0.update_if_active(update) {
            events.raise();
        }
    }
}
