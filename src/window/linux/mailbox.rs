//! What wakes an event loop that sleeps on its connection to the window
//! system: posts from any thread, and deadlines.

use std::fmt::{self, Debug, Formatter};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryIter};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use super::super::{AccessRequest, SystemError, WindowId};

// ========================================================================
// Data Structures
// ========================================================================

/// Where an event loop gets what its proxies post.
pub(crate) struct Mailbox<T: 'static> {
    inbox: Receiver<Posted<T>>,
    proxy: Proxy<T>,
    /// Readable when a proxy has posted.
    woken: UnixStream,
}

/// Posts to an event loop from any thread.
pub(crate) struct Proxy<T: 'static> {
    outbox: Sender<Posted<T>>,
    wake: Arc<UnixStream>,
}

/// What was posted to an event loop.
pub(crate) enum Posted<T> {
    /// What an assistive technology asked of a window.
    Access(WindowId, AccessRequest),
    /// What a proxy posted.
    Proxy(T),
}

// ========================================================================
// Mailbox Implementations
// ========================================================================

impl<T: 'static> Mailbox<T> {
    /// An empty mailbox.
    pub(crate) fn new() -> Result<Self, SystemError> {
        let (outbox, inbox) = mpsc::channel();
        let (woken, wake) = UnixStream::pair()?;
        woken.set_nonblocking(true)?;
        wake.set_nonblocking(true)?;
        Ok(Self {
            inbox,
            proxy: Proxy {
                outbox,
                wake: Arc::new(wake),
            },
            woken,
        })
    }

    /// A proxy posting here.
    pub(crate) fn proxy(&self) -> Proxy<T> {
        self.proxy.clone()
    }

    /// Takes out what has been posted.
    pub(crate) fn take(&self) -> TryIter<'_, Posted<T>> {
        self.inbox.try_iter()
    }

    /// What is readable once something was posted.
    pub(crate) fn as_fd(&self) -> BorrowedFd<'_> {
        self.woken.as_fd()
    }

    /// Notes that the loop is awake, so the next post wakes it again.
    pub(crate) fn drain_wakes(&self) -> Result<(), SystemError> {
        let mut bytes = [0; 64];
        loop {
            match (&self.woken).read(&mut bytes) {
                Ok(0) => return Ok(()),
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error.into()),
            }
        }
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
        // A full stream wakes the loop as well as one more byte would.
        let _ = (&*self.wake).write(&[0]);
        Ok(())
    }
}

impl<T: 'static> Clone for Proxy<T> {
    fn clone(&self) -> Self {
        Self {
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
// Functions
// ========================================================================

/// Sleeps until one of `sources` has something to read or `deadline` comes,
/// and says of each whether it has.
pub(crate) fn sleep(
    sources: &[BorrowedFd<'_>],
    deadline: Option<Instant>,
) -> Result<Vec<bool>, SystemError> {
    let timeout = deadline
        .map(|deadline| deadline.saturating_duration_since(Instant::now()))
        .map(timespec);
    let mut waited: Vec<_> = sources
        .iter()
        .map(|source| PollFd::from_borrowed_fd(*source, PollFlags::IN))
        .collect();
    match poll(&mut waited, timeout.as_ref()) {
        Ok(_) | Err(Errno::INTR) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(waited.iter().map(|fd| !fd.revents().is_empty()).collect())
}

/// `duration` as the system takes it.
fn timespec(duration: Duration) -> Timespec {
    Timespec {
        tv_nsec: duration.subsec_nanos().into(),
        tv_sec: i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
    }
}
