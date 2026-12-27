//! The turn of an event loop where the loops of the system's own reach it,
//! which run while the user moves a window or has a menu open.

use std::cell::Cell;
use std::mem;
use std::ptr::NonNull;

// ========================================================================
// Data Structures
// ========================================================================

/// The turn of the event loop, where the system's own loops find it while
/// the event loop runs.
#[derive(Default)]
pub(super) struct Turns(Cell<Option<NonNull<dyn FnMut()>>>);

// ========================================================================
// Turns Implementations
// ========================================================================

impl Turns {
    /// Runs `body`, during which [`Turns::take`] runs `turn`.
    #[allow(unsafe_code)]
    pub(super) fn during(&self, turn: &mut dyn FnMut(), body: impl FnOnce()) {
        /// Forgets the turn also when `body` panics.
        struct Ended<'a>(&'a Turns);
        impl Drop for Ended<'_> {
            fn drop(&mut self) {
                self.0.0.set(None);
            }
        }
        // SAFETY: only the lifetime changes, and `Ended` takes the pointer
        // away again before `turn` can be gone.
        let turn: NonNull<dyn FnMut()> = unsafe {
            mem::transmute::<NonNull<dyn FnMut() + '_>, NonNull<dyn FnMut()>>(NonNull::from(turn))
        };
        self.0.set(Some(turn));
        let _ended = Ended(self);
        body();
    }

    /// Takes a turn, unless one is being taken already or the loop does not
    /// run, and says whether it did.
    #[allow(unsafe_code)]
    pub(super) fn take(&self) -> bool {
        let Some(mut turn) = self.0.take() else {
            return false;
        };
        // SAFETY: the pointer is there only while the closure is borrowed
        // for it, and taken out while it runs, so nothing else uses it.
        unsafe { turn.as_mut()() };
        self.0.set(Some(turn));
        true
    }
}
