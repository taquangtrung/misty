//! What proxies post to the event loop from any thread, on Windows and
//! macOS, whose loops are woken by a call.

use std::fmt::{self, Debug, Formatter};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};

use super::{AccessRequest, WindowId};

// ========================================================================
// Data Structures
// ========================================================================

/// Where an event loop gets what its proxies post.
pub(super) struct Mailbox<T: 'static> {
    inbox: Receiver<Posted<T>>,
    proxy: Proxy<T>,
}

/// Posts to an event loop from any thread.
pub(crate) struct Proxy<T: 'static> {
    /// Whether the loop was woken and did not look yet.
    is_waking: Arc<AtomicBool>,
    outbox: Sender<Posted<T>>,
    /// Wakes the loop.
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// Posts what an assistive technology asks of one window, from any thread.
pub(super) struct Asker<T: 'static> {
    proxy: Proxy<T>,
    window: WindowId,
}

/// What was posted to an event loop.
pub(super) enum Posted<T> {
    /// What an assistive technology asked of a window.
    Access(WindowId, AccessRequest),
    /// What a proxy posted.
    Proxy(T),
}

// ========================================================================
// Mailbox Implementations
// ========================================================================

impl<T: 'static> Mailbox<T> {
    /// An empty mailbox of the loop that `wake` wakes, also while the system
    /// runs a loop of its own, as when the user moves a window.
    pub(super) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (outbox, inbox) = mpsc::channel();
        Self {
            inbox,
            proxy: Proxy {
                is_waking: Arc::default(),
                outbox,
                wake: Arc::new(wake),
            },
        }
    }

    /// A proxy posting here.
    pub(super) fn proxy(&self) -> Proxy<T> {
        self.proxy.clone()
    }

    /// Takes out the next that was posted. What is posted from here on
    /// wakes the loop anew.
    pub(super) fn take(&self) -> Option<Posted<T>> {
        self.proxy.is_waking.store(false, Ordering::SeqCst);
        self.inbox.try_recv().ok()
    }
}

// ========================================================================
// Proxy Implementations
// ========================================================================

impl<T: 'static> Proxy<T> {
    /// Posts `posted`, waking the loop; it comes back once the loop has
    /// ended.
    pub(crate) fn send(&self, posted: T) -> Result<(), T> {
        self.post(Posted::Proxy(posted))
            .map_err(|returned| match returned {
                Posted::Proxy(posted) => posted,
                Posted::Access(..) => unreachable!("what a proxy posts comes back as it was"),
            })
    }

    /// Posts what an assistive technology asked of `window`.
    fn ask(&self, window: WindowId, request: AccessRequest) {
        // A loop that has ended has no window left to ask.
        let _ = self.post(Posted::Access(window, request));
    }

    /// Posts `posted` and wakes the loop.
    fn post(&self, posted: Posted<T>) -> Result<(), Posted<T>> {
        self.outbox.send(posted).map_err(|error| error.0)?;
        if !self.is_waking.swap(true, Ordering::SeqCst) {
            (self.wake)();
        }
        Ok(())
    }
}

impl<T: 'static> Clone for Proxy<T> {
    fn clone(&self) -> Self {
        Self {
            is_waking: Arc::clone(&self.is_waking),
            outbox: self.outbox.clone(),
            wake: Arc::clone(&self.wake),
        }
    }
}

impl<T: 'static> Debug for Proxy<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proxy").finish_non_exhaustive()
    }
}

// ========================================================================
// Asker Implementations
// ========================================================================

impl<T: 'static> Asker<T> {
    /// Posts what is asked of `window` through `proxy`.
    pub(super) fn new(window: WindowId, proxy: &Proxy<T>) -> Self {
        Self {
            proxy: proxy.clone(),
            window,
        }
    }
}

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
