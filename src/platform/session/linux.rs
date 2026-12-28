//! The end of the session over D-Bus, from two services, as no one of them
//! tells of every end: the session manager of GNOME and the desktops made
//! from it (Cinnamon, MATE, Budgie) of logging out, and the login service of
//! systemd of turning the computer off, on every desktop. KDE has each
//! window asked to close as the user logs out, which needs nothing here.

use std::env;
use std::thread;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedFd, OwnedObjectPath};

use super::super::program::program_name;

// ========================================================================
// Constants
// ========================================================================

/// The session manager, its object, and its interface, which has the same
/// name.
const MANAGER: &str = "org.gnome.SessionManager";
const MANAGER_PATH: &str = "/org/gnome/SessionManager";

/// The method that has the manager tell this app of the end. It gives the
/// object that tells.
const REGISTER: &str = "RegisterClient";

/// The interface of that object, its signals, and the answer to both.
const CLIENT_INTERFACE: &str = "org.gnome.SessionManager.ClientPrivate";
const ASKS: &str = "QueryEndSession";
const ENDS: &str = "EndSession";
const ANSWER: &str = "EndSessionResponse";

/// What the manager names an app by that it started itself.
const STARTUP_ID: &str = "DESKTOP_AUTOSTART_ID";

/// The login service, its object, and its interface.
const LOGIN: &str = "org.freedesktop.login1";
const LOGIN_PATH: &str = "/org/freedesktop/login1";
const LOGIN_INTERFACE: &str = "org.freedesktop.login1.Manager";

/// The signal that the computer turns off, or no longer does, and the method
/// that delays it, with what it asks to delay and how.
const TURNS_OFF: &str = "PrepareForShutdown";
const INHIBIT: &str = "Inhibit";
const DELAYED: &str = "shutdown";
const DELAY: &str = "delay";

/// What the system may say the end is delayed for.
const REASON: &str = "Saving what is open";

// ========================================================================
// Functions
// ========================================================================

/// Calls `hold_up` at each end of the session, and lets the session go on
/// ending once it returns.
pub(super) fn watch(hold_up: impl Fn() + Clone + Send + 'static) {
    let held = hold_up.clone();
    thread::spawn(move || {
        if let Err(error) = follow_manager(&held) {
            log::debug!("the session manager tells nothing of logging out: {error}");
        }
    });
    thread::spawn(move || {
        if let Err(error) = follow_login(&hold_up) {
            log::debug!("the login service tells nothing of turning off: {error}");
        }
    });
}

/// Follows the session manager until its connection ends.
fn follow_manager(hold_up: &impl Fn()) -> zbus::Result<()> {
    let connection = Connection::session()?;
    let startup_id = env::var(STARTUP_ID).unwrap_or_default();
    let client: OwnedObjectPath = connection
        .call_method(
            Some(MANAGER),
            MANAGER_PATH,
            Some(MANAGER),
            REGISTER,
            &(program_name(), startup_id),
        )?
        .body()
        .deserialize()?;
    let client = Proxy::new(&connection, MANAGER, client, CLIENT_INTERFACE)?;
    for signal in client.receive_all_signals()? {
        let header = signal.header();
        match header.member().map(|member| member.as_str()) {
            // Whether the app may end is not asked of it: the user said so.
            Some(ASKS) => {}
            Some(ENDS) => hold_up(),
            _ => continue,
        }
        client.call_method(ANSWER, &(true, ""))?;
    }
    Ok(())
}

/// Follows the login service until its connection ends.
fn follow_login(hold_up: &impl Fn()) -> zbus::Result<()> {
    let connection = Connection::system()?;
    let login = Proxy::new(&connection, LOGIN, LOGIN_PATH, LOGIN_INTERFACE)?;
    let signals = login.receive_signal(TURNS_OFF)?;
    let mut delay = Some(take_delay(&login)?);
    for signal in signals {
        let is_ending: bool = signal.body().deserialize()?;
        if is_ending {
            hold_up();
            // The computer turns off once nobody holds one.
            drop(delay.take());
        } else {
            delay = Some(take_delay(&login)?);
        }
    }
    Ok(())
}

/// Has turning the computer off wait until what this gives is dropped, or
/// for the few seconds the system allows.
fn take_delay(login: &Proxy<'_>) -> zbus::Result<OwnedFd> {
    login.call(INHIBIT, &(DELAYED, program_name(), REASON, DELAY))
}
