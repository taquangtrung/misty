//! The X11 clipboard in kinds of any name: owned by a hidden window on a
//! thread of its own, which answers the apps that paste until another app
//! copies something.

use std::env;
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;
use x11rb::connection::Connection;
use x11rb::errors::{ConnectError, ConnectionError, ReplyError, ReplyOrIdError};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, SELECTION_NOTIFY_EVENT,
    SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

// ========================================================================
// Constants
// ========================================================================

/// The selection that is the clipboard, and the kind asking which others
/// there are.
const CLIPBOARD: &str = "CLIPBOARD";
const TARGETS: &str = "TARGETS";

/// The property of the hidden window an answer is put in.
const ANSWER: &str = "MISTY_CLIPBOARD";

/// The variable naming the X server there is.
const DISPLAY: &str = "DISPLAY";

/// How long the app that copied has to answer, and how often to look.
const PATIENCE: Duration = Duration::from_millis(500);
const LOOK_AGAIN: Duration = Duration::from_millis(2);

/// The longest answer read, in units of four bytes.
const LONGEST_ANSWER: u32 = 1 << 20;

// ========================================================================
// Data Structures
// ========================================================================

/// Why the clipboard could not be reached.
#[derive(Debug, Error)]
pub(super) enum X11Error {
    #[error("cannot reach the X server: {0}")]
    Connect(#[from] ConnectError),
    #[error("the X connection broke: {0}")]
    Connection(#[from] ConnectionError),
    #[error("the X server refused the request: {0}")]
    Reply(#[from] ReplyError),
    #[error("the X server refused the request: {0}")]
    ReplyOrId(#[from] ReplyOrIdError),
    #[error("another app took the clipboard at the same time")]
    Taken,
}

/// A hidden window and its connection.
struct Hidden {
    connection: RustConnection,
    window: u32,
}

/// What the clipboard gives, by the atom of its kind.
struct Offer {
    hidden: Hidden,
    kinds: Vec<(Atom, String)>,
    targets: Atom,
}

// ========================================================================
// Hidden Implementations
// ========================================================================

impl Hidden {
    fn open() -> Result<Self, X11Error> {
        let (connection, screen) = x11rb::connect(None)?;
        let root = connection.setup().roots[screen].root;
        let window = connection.generate_id()?;
        let looks = CreateWindowAux::new();
        let class = WindowClass::INPUT_ONLY;
        connection
            .create_window(0, window, root, 0, 0, 1, 1, 0, class, 0, &looks)?
            .check()?;
        Ok(Self { connection, window })
    }

    /// The number the server knows `name` by.
    fn atom(&self, name: &str) -> Result<Atom, X11Error> {
        let asked = self.connection.intern_atom(false, name.as_bytes())?;
        Ok(asked.reply()?.atom)
    }
}

// ========================================================================
// Offer Implementations
// ========================================================================

impl Offer {
    /// Answers the apps that paste, until another app copies something or
    /// the server is gone.
    fn serve(&self) {
        while let Ok(event) = self.hidden.connection.wait_for_event() {
            match event {
                Event::SelectionClear(_) => return,
                Event::SelectionRequest(request) => {
                    if let Err(error) = self.answer(&request) {
                        log::debug!("an app that pastes got no answer: {error}");
                    }
                }
                _ => {}
            }
        }
    }

    /// Gives an app what it asks for, or tells it that there is none.
    fn answer(&self, request: &SelectionRequestEvent) -> Result<(), X11Error> {
        let connection = &self.hidden.connection;
        // Old apps leave the property's name out and mean the kind's.
        let property = match request.property {
            x11rb::NONE => request.target,
            property => property,
        };
        let (requestor, target) = (request.requestor, request.target);
        let mode = PropMode::REPLACE;
        let given = self.kinds.iter().find(|(kind, _)| *kind == target);
        let property = if let Some((kind, text)) = given {
            let bytes = text.as_bytes();
            connection.change_property8(mode, requestor, property, *kind, bytes)?;
            property
        } else if target == self.targets {
            let mut kinds: Vec<Atom> = self.kinds.iter().map(|(kind, _)| *kind).collect();
            kinds.push(self.targets);
            let kind = AtomEnum::ATOM;
            connection.change_property32(mode, requestor, property, kind, &kinds)?;
            property
        } else {
            x11rb::NONE
        };
        let answer = SelectionNotifyEvent {
            property,
            requestor,
            response_type: SELECTION_NOTIFY_EVENT,
            selection: request.selection,
            sequence: 0,
            target,
            time: request.time,
        };
        connection.send_event(false, requestor, EventMask::NO_EVENT, answer)?;
        connection.flush()?;
        Ok(())
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Whether there is an X server.
pub(super) fn is_there() -> bool {
    env::var_os(DISPLAY).is_some()
}

/// Puts what `kinds` name on the clipboard, given until another app copies
/// something.
pub(super) fn offer(kinds: Vec<(&'static str, String)>) -> Result<(), X11Error> {
    let hidden = Hidden::open()?;
    let clipboard = hidden.atom(CLIPBOARD)?;
    let targets = hidden.atom(TARGETS)?;
    let kinds: Result<Vec<_>, X11Error> = kinds
        .into_iter()
        .map(|(kind, text)| Ok((hidden.atom(kind)?, text)))
        .collect();
    let kinds = kinds?;
    let (connection, window) = (&hidden.connection, hidden.window);
    connection
        .set_selection_owner(window, clipboard, x11rb::CURRENT_TIME)?
        .check()?;
    if connection.get_selection_owner(clipboard)?.reply()?.owner != window {
        return Err(X11Error::Taken);
    }
    let offer = Offer {
        hidden,
        kinds,
        targets,
    };
    thread::spawn(move || offer.serve());
    Ok(())
}

/// What is on the clipboard as `kind`; `None` when it is not there as that,
/// or the app that copied it does not answer in time.
pub(super) fn read(kind: &str) -> Result<Option<Vec<u8>>, X11Error> {
    let hidden = Hidden::open()?;
    let (clipboard, kind) = (hidden.atom(CLIPBOARD)?, hidden.atom(kind)?);
    let answer = hidden.atom(ANSWER)?;
    let (connection, window) = (&hidden.connection, hidden.window);
    connection.convert_selection(window, clipboard, kind, answer, x11rb::CURRENT_TIME)?;
    connection.flush()?;
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end {
        match connection.poll_for_event()? {
            Some(Event::SelectionNotify(event)) if event.property == x11rb::NONE => {
                return Ok(None);
            }
            Some(Event::SelectionNotify(_)) => {
                let any = AtomEnum::ANY;
                let given = connection
                    .get_property(true, window, answer, any, 0, LONGEST_ANSWER)?
                    .reply()?;
                return Ok((given.type_ == kind).then_some(given.value));
            }
            Some(_) => {}
            None => thread::sleep(LOOK_AGAIN),
        }
    }
    Ok(None)
}
