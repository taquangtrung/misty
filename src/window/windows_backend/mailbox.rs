//! What proxies post to the event loop from any thread. A message to the
//! loop's own hidden window wakes it, which also reaches it while Windows
//! runs a loop of its own, as when the user moves a window.

use std::fmt::{self, Debug, Formatter};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use super::super::{AccessRequest, WindowId};
use super::system::{self, Handle};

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
    /// The loop's own window, which messages wake it through.
    hub: Handle,
    /// Whether a message to wake the loop is under way.
    is_waking: Arc<AtomicBool>,
    outbox: Sender<Posted<T>>,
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
    /// An empty mailbox of the loop whose own window is `hub`.
    pub(super) fn new(hub: Handle) -> Self {
        let (outbox, inbox) = mpsc::channel();
        Self {
            inbox,
            proxy: Proxy {
                hub,
                is_waking: Arc::default(),
                outbox,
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
    pub(super) fn ask(&self, window: WindowId, request: AccessRequest) {
        // A loop that has ended has no window left to ask.
        let _ = self.post(Posted::Access(window, request));
    }

    /// Posts `posted` and wakes the loop.
    fn post(&self, posted: Posted<T>) -> Result<(), Posted<T>> {
        self.outbox.send(posted).map_err(|error| error.0)?;
        if !self.is_waking.swap(true, Ordering::SeqCst) {
            system::wake(self.hub);
        }
        Ok(())
    }
}

impl<T: 'static> Clone for Proxy<T> {
    fn clone(&self) -> Self {
        Self {
            hub: self.hub,
            is_waking: Arc::clone(&self.is_waking),
            outbox: self.outbox.clone(),
        }
    }
}

impl<T: 'static> Debug for Proxy<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proxy").finish_non_exhaustive()
    }
}
