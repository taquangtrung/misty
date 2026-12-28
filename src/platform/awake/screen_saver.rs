//! The screen saver service of the desktop over D-Bus, which GNOME, KDE, and
//! most others have, and which is what locks and dims the screen there.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use zbus::blocking::Connection;

use super::super::program::program_name;

// ========================================================================
// Constants
// ========================================================================

/// The service, its object, and its interface, which has the same name.
const SERVICE: &str = "org.freedesktop.ScreenSaver";
const PATH: &str = "/org/freedesktop/ScreenSaver";

/// The method that keeps the screen awake. It gives a number to name when
/// it may sleep, and forgets one whose app is gone.
const INHIBIT: &str = "Inhibit";
const UNINHIBIT: &str = "UnInhibit";

/// What the desktop may say the screen is awake for.
const REASON: &str = "Showing something to watch";

// ========================================================================
// Data Structures
// ========================================================================

/// Keeps the screen awake until dropped. The service is asked on a thread,
/// so that a slow one holds up no frame.
#[derive(Debug)]
pub(crate) struct Hold {
    /// Ends the thread's wait as it is dropped; nothing is sent.
    _until: Sender<()>,
}

// ========================================================================
// Hold Implementations
// ========================================================================

impl Hold {
    /// Asks the desktop to keep the screen awake.
    pub(crate) fn new() -> Self {
        let (until, dropped) = channel();
        thread::spawn(move || {
            if let Err(error) = inhibit(&dropped) {
                log::debug!("the desktop's screen saver was not asked to wait: {error}");
            }
        });
        Self { _until: until }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Keeps the screen awake until `dropped` says that nobody wants it so.
fn inhibit(dropped: &Receiver<()>) -> zbus::Result<()> {
    let connection = Connection::session()?;
    let ask = |method, body: &(&str, &str)| {
        connection.call_method(Some(SERVICE), PATH, Some(SERVICE), method, body)
    };
    let cookie: u32 = ask(INHIBIT, &(&program_name(), REASON))?
        .body()
        .deserialize()?;
    // Nothing is ever sent, so this ends as the other side is dropped.
    let _ = dropped.recv();
    connection.call_method(Some(SERVICE), PATH, Some(SERVICE), UNINHIBIT, &(cookie,))?;
    Ok(())
}
