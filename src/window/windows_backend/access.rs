//! Accessibility over AccessKit's adapter for Windows, which listens in on
//! the messages of its window.

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_windows::SubclassingAdapter;

use super::super::{AccessRequest, WindowEvent, WindowId};
use super::{Proxy, Window};

// ========================================================================
// Data Structures
// ========================================================================

/// Shows one window's accessibility tree to assistive technologies.
pub(crate) struct AccessAdapter(SubclassingAdapter);

/// A window event; this backend has none but the layer's own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RawEvent<'a>(pub(super) &'a WindowEvent);

/// Posts what is asked of one window, from any thread.
struct Asker<T: 'static> {
    proxy: Proxy<T>,
    window: WindowId,
}

// ========================================================================
// AccessAdapter Implementations
// ========================================================================

impl AccessAdapter {
    /// The adapter of `window`, which must not have been shown yet; what is
    /// asked of the window comes through the loop of `proxy`.
    pub(crate) fn new<T: Send + 'static>(window: &Window, proxy: &Proxy<T>) -> Self {
        let asker = || Asker {
            proxy: proxy.clone(),
            window: window.id(),
        };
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

// ========================================================================
// Asker Implementations
// ========================================================================

impl<T: Send + 'static> ActionHandler for Asker<T> {
    fn do_action(&mut self, request: ActionRequest) {
        self.proxy.ask(self.window, AccessRequest::Action(request));
    }
}

impl<T: Send + 'static> ActivationHandler for Asker<T> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.proxy.ask(self.window, AccessRequest::InitialTree);
        None
    }
}
