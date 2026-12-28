//! The print dialog of the desktop's portal, asked for over D-Bus, which
//! works in a sandbox too: the portal is handed the document, shows the
//! dialog, and prints.

use std::collections::HashMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{Fd, OwnedObjectPath, OwnedValue, Value};

use super::super::super::window::Window;
use super::{PrintAnswer, PrintError, PrintJob, Printed};

// ========================================================================
// Constants
// ========================================================================

/// The portal, its object, and its interface for printing.
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PRINT_INTERFACE: &str = "org.freedesktop.portal.Print";

/// The method that shows the dialog and prints. It gives the object that
/// answers.
const PRINT: &str = "Print";

/// The interface of that object, its answer, and where it is, under the
/// name of the connection that asks and a name it chooses.
const REQUEST_INTERFACE: &str = "org.freedesktop.portal.Request";
const RESPONSE: &str = "Response";
const REQUEST_PATHS: &str = "/org/freedesktop/portal/desktop/request";
const HANDLE_TOKEN: &str = "handle_token";

/// The answers: the user printed, or closed the dialog.
const ANSWER_DONE: u32 = 0;
const ANSWER_CANCELLED: u32 = 1;

/// Only the user may read the document while it has a name.
const PRIVATE: u32 = 0o600;

/// How many documents this program printed, to name each one's file and
/// request.
static COUNT: AtomicU32 = AtomicU32::new(0);

// ========================================================================
// Functions
// ========================================================================

/// Shows the dialog for `job` over `parent`, if any, and calls `answer`
/// once it is closed.
pub(crate) fn show(job: PrintJob, parent: Option<&Arc<Window>>, answer: PrintAnswer) {
    let parent = parent.map_or_else(String::new, |window| name_of(window));
    thread::spawn(move || {
        let connection =
            Connection::session().map_err(|error| PrintError::NoDialog(error.to_string()));
        answer(connection.and_then(|connection| print_over(&connection, &job, &parent)));
    });
}

/// How the portal names `window`: by its number on X11, and not at all on
/// Wayland, where the dialog opens on its own.
fn name_of(window: &Window) -> String {
    match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Xcb(window)) => format!("x11:{:x}", window.window),
        Ok(RawWindowHandle::Xlib(window)) => format!("x11:{:x}", window.window),
        Ok(_) | Err(_) => String::new(),
    }
}

/// Prints `job` through the portal at `connection`, and waits for the user.
fn print_over(
    connection: &Connection,
    job: &PrintJob,
    parent: &str,
) -> Result<Printed, PrintError> {
    let failed = |error: io::Error| PrintError::Failed(error.to_string());
    let missing = |error: zbus::Error| PrintError::NoDialog(error.to_string());
    let document = unnamed_file(&job.bytes).map_err(failed)?;
    let token = format!("misty_{}_{}", process::id(), next_number());
    // Heard before it is asked, or a quick answer would be missed.
    let request = request_path(connection, &token);
    let request = Proxy::new(connection, PORTAL, request, REQUEST_INTERFACE).map_err(missing)?;
    let mut answers = request.receive_signal(RESPONSE).map_err(missing)?;

    let portal = Proxy::new(connection, PORTAL, PORTAL_PATH, PRINT_INTERFACE).map_err(missing)?;
    let options = HashMap::from([(HANDLE_TOKEN, Value::from(token))]);
    let _: OwnedObjectPath = portal
        .call(
            PRINT,
            &(parent, job.title.as_str(), Fd::from(&document), options),
        )
        .map_err(missing)?;
    let gone = || PrintError::Failed("the portal went away".to_owned());
    let answered = answers.next().ok_or_else(gone)?;
    let (code, _): (u32, HashMap<String, OwnedValue>) = answered
        .body()
        .deserialize()
        .map_err(|error| PrintError::Failed(error.to_string()))?;
    match code {
        ANSWER_DONE => Ok(Printed::Sent),
        ANSWER_CANCELLED => Ok(Printed::Cancelled),
        code => Err(PrintError::Failed(format!("the portal gave up ({code})"))),
    }
}

/// Where the portal puts the object that answers a request named `token` of
/// `connection`.
fn request_path(connection: &Connection, token: &str) -> String {
    let sender = connection
        .unique_name()
        .map(|name| name.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    format!("{REQUEST_PATHS}/{sender}/{token}")
}

/// A file of `bytes`, at its start, that has no name anymore: it is gone once
/// nobody reads it.
fn unnamed_file(bytes: &[u8]) -> io::Result<File> {
    let name = format!("misty-print-{}-{}.pdf", process::id(), next_number());
    let path = env::temp_dir().join(name);
    let mut file = OpenOptions::new()
        .create_new(true)
        .mode(PRIVATE)
        .read(true)
        .write(true)
        .open(&path)?;
    let written = file.write_all(bytes);
    fs::remove_file(&path)?;
    written?;
    file.seek(SeekFrom::Start(0))?;
    Ok(file)
}

/// A number no other call was given.
fn next_number() -> u32 {
    COUNT.fetch_add(1, Ordering::Relaxed)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn test_the_document_is_read_from_its_start_and_has_no_name() {
        let mut file = unnamed_file(b"%PDF").expect("a file");
        let mut read = Vec::new();
        file.read_to_end(&mut read).expect("read");
        assert_eq!(read, b"%PDF");
        let prefix = format!("misty-print-{}-", process::id());
        let left = fs::read_dir(env::temp_dir())
            .expect("a directory")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix));
        assert_eq!(left.count(), 0);
    }
}
