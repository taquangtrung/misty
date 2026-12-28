//! What stands in for the desktop and for other apps while a script beside
//! this file tries the probe on Linux. It says on standard output what it
//! does, or was asked.
//!
//! - `close WINDOW` asks the X11 window with this number to close, as its
//!   close button does.
//! - `desktop` is what the desktop has on the session bus: its screen saver,
//!   which says who has it wait, its session manager, which logs the user out
//!   when told `Logout`, the login service, which turns the computer off
//!   when told `PowerOff` (the real one is on the system bus), and its portal,
//!   whose one setting has the window buttons at the left.
//! - `blank` has the X server's own screen saver come on after a second
//!   without input, and says whether it did.
//! - `drag WINDOW X Y` drags an image from an X11 app onto the window with
//!   this number, at this place on the desktop, in pieces, as apps give what
//!   is large.
//!
//! ```sh
//! cargo run -p misty --example window_probe_peer -- desktop
//! ```

#[cfg(target_os = "linux")]
mod linux {
    use std::env;
    use std::error::Error;
    use std::io::{self, Cursor, Read};
    use std::os::unix::net::UnixStream;
    use std::thread;
    use std::time::{Duration, Instant};

    use image::{ImageFormat, RgbaImage};
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::screensaver::{ConnectionExt as _, State};
    use x11rb::protocol::xproto::{
        Atom, Blanking, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _,
        CreateWindowAux, EventMask, Exposures, PropMode, Property, SELECTION_NOTIFY_EVENT,
        ScreenSaver, SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
    };
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;
    use zbus::blocking::connection::Builder;
    use zbus::object_server::SignalEmitter;
    use zbus::zvariant::{ObjectPath, OwnedFd, OwnedObjectPath, OwnedValue, Str};

    // ====================================================================
    // Constants
    // ====================================================================

    /// The screen saver service, and its object.
    const SERVICE: &str = "org.freedesktop.ScreenSaver";
    const PATH: &str = "/org/freedesktop/ScreenSaver";

    /// The number that names the one who has it wait.
    const COOKIE: u32 = 41;

    /// The session manager, its object, and the one for each app.
    const MANAGER: &str = "org.gnome.SessionManager";
    const MANAGER_PATH: &str = "/org/gnome/SessionManager";
    const CLIENT_PATH: &str = "/org/gnome/SessionManager/Client1";

    /// The login service and its object.
    const LOGIN: &str = "org.freedesktop.login1";
    const LOGIN_PATH: &str = "/org/freedesktop/login1";

    /// The portal, its object, and the setting it has: which buttons title
    /// bars have, the left ones before the colon.
    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
    const BUTTON_LAYOUT_KEY: &str = "button-layout";
    const BUTTON_LAYOUT: &str = "close,minimize,maximize:appmenu";

    /// After how many seconds without input the X server's screen saver
    /// comes on, and how long to watch for it.
    const IDLE_SECONDS: i16 = 1;
    const WATCHED: Duration = Duration::from_secs(4);

    /// How often to look for what is waited for, and for how long at most.
    const LOOK_AGAIN: Duration = Duration::from_millis(20);
    const PATIENCE: Duration = Duration::from_secs(10);

    /// The image dragged: its kind, its size, and how much of it goes in one
    /// piece.
    const IMAGE_KIND: &str = "image/png";
    const IMAGE_SIDE: u32 = 250;
    const PIECE: usize = 40_000;

    /// The version of the drag and drop protocol spoken, and where it is in
    /// the message that something came.
    const DRAG_VERSION: u32 = 5;
    const VERSION_SHIFT: u32 = 24;

    // ====================================================================
    // Data Structures
    // ====================================================================

    type Outcome<T> = Result<T, Box<dyn Error>>;

    /// What the session manager has for the app.
    #[derive(Default)]
    struct Client {
        /// Whether it said that it may end, so what it says next is that it
        /// has saved.
        may_end: bool,
    }

    /// The login service.
    #[derive(Default)]
    struct Login {
        /// Says as it ends that the app no longer holds up turning off.
        held: Option<UnixStream>,
    }

    /// The session manager.
    struct Manager;

    /// The desktop portal.
    struct Portal;

    /// The desktop's screen saver.
    struct Saver;

    /// An app that drags an image onto a window.
    struct Source {
        atoms: Atoms,
        connection: RustConnection,
        /// The image, as the bytes of a file.
        image: Vec<u8>,
        /// How much of it was given.
        sent: usize,
        /// Where the pieces go, once asked for.
        given_to: Option<(u32, Atom)>,
        target: u32,
        window: u32,
    }

    x11rb::atom_manager! {
        Atoms: AtomsCookie {
            INCR,
            IMAGE: IMAGE_KIND.as_bytes(),
            XdndActionCopy,
            XdndDrop,
            XdndEnter,
            XdndFinished,
            XdndPosition,
            XdndSelection,
            XdndStatus,
            WM_DELETE_WINDOW,
            WM_PROTOCOLS,
        }
    }

    // ====================================================================
    // Client Implementations
    // ====================================================================

    #[zbus::interface(name = "org.gnome.SessionManager.ClientPrivate")]
    impl Client {
        async fn end_session_response(
            &mut self,
            is_ok: bool,
            _reason: &str,
            #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        ) -> zbus::fdo::Result<()> {
            if std::mem::replace(&mut self.may_end, true) {
                println!("has saved: {is_ok}");
            } else {
                Self::end_session(&emitter, 0).await?;
            }
            Ok(())
        }

        #[zbus(signal)]
        async fn query_end_session(emitter: &SignalEmitter<'_>, flags: u32) -> zbus::Result<()>;

        #[zbus(signal)]
        async fn end_session(emitter: &SignalEmitter<'_>, flags: u32) -> zbus::Result<()>;
    }

    // ====================================================================
    // Login Implementations
    // ====================================================================

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl Login {
        fn inhibit(
            &mut self,
            what: &str,
            who: &str,
            _why: &str,
            mode: &str,
        ) -> zbus::fdo::Result<OwnedFd> {
            let failed = |error: io::Error| zbus::fdo::Error::Failed(error.to_string());
            let (held, given) = UnixStream::pair().map_err(failed)?;
            println!("{mode}s {what} for {who}");
            self.held = Some(held);
            Ok(std::os::fd::OwnedFd::from(given).into())
        }

        async fn power_off(
            &mut self,
            _interactive: bool,
            #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        ) -> zbus::fdo::Result<()> {
            Self::prepare_for_shutdown(&emitter, true).await?;
            if let Some(mut held) = self.held.take() {
                thread::spawn(move || {
                    // Nothing is written, so this ends as the app lets go.
                    let _ = held.read(&mut [0]);
                    println!("turns off");
                });
            }
            Ok(())
        }

        #[zbus(signal)]
        async fn prepare_for_shutdown(
            emitter: &SignalEmitter<'_>,
            starts: bool,
        ) -> zbus::Result<()>;
    }

    // ====================================================================
    // Manager Implementations
    // ====================================================================

    #[zbus::interface(name = "org.gnome.SessionManager")]
    impl Manager {
        fn register_client(&self, app: &str, _startup_id: &str) -> OwnedObjectPath {
            println!("knows {app}");
            ObjectPath::from_static_str_unchecked(CLIENT_PATH).into()
        }

        async fn logout(
            &self,
            _mode: u32,
            #[zbus(connection)] connection: &zbus::Connection,
        ) -> zbus::fdo::Result<()> {
            let emitter = SignalEmitter::new(connection, CLIENT_PATH)?;
            Client::query_end_session(&emitter, 0).await?;
            Ok(())
        }
    }

    // ====================================================================
    // Portal Implementations
    // ====================================================================

    #[zbus::interface(name = "org.freedesktop.portal.Settings")]
    impl Portal {
        fn read_one(&self, _namespace: &str, key: &str) -> zbus::fdo::Result<OwnedValue> {
            match key {
                BUTTON_LAYOUT_KEY => Ok(Str::from_static(BUTTON_LAYOUT).into()),
                _ => Err(zbus::fdo::Error::Failed("no such setting".to_owned())),
            }
        }
    }

    // ====================================================================
    // Saver Implementations
    // ====================================================================

    #[zbus::interface(name = "org.freedesktop.ScreenSaver")]
    impl Saver {
        fn inhibit(&self, app: &str, reason: &str) -> u32 {
            println!("waits for {app}: {reason}");
            COOKIE
        }

        #[zbus(name = "UnInhibit")]
        fn uninhibit(&self, cookie: u32) {
            println!("waits no longer for {cookie}");
        }
    }

    // ====================================================================
    // Source Implementations
    // ====================================================================

    impl Source {
        fn open(target: u32) -> Outcome<Self> {
            let (connection, screen) = x11rb::connect(None)?;
            let root = connection.setup().roots[screen].root;
            let atoms = Atoms::new(&connection)?.reply()?;
            let window = connection.generate_id()?;
            let looks = CreateWindowAux::new();
            let class = WindowClass::INPUT_ONLY;
            connection.create_window(0, window, root, 0, 0, 1, 1, 0, class, 0, &looks)?;
            connection.set_selection_owner(window, atoms.XdndSelection, x11rb::CURRENT_TIME)?;
            Ok(Self {
                atoms,
                connection,
                image: noise()?,
                sent: 0,
                given_to: None,
                target,
                window,
            })
        }

        /// Drags to the place `x` and `y` on the desktop, drops at once, and
        /// goes on until the window has it all.
        fn drag(&mut self, x: u32, y: u32) -> Outcome<()> {
            let Atoms {
                IMAGE,
                XdndActionCopy,
                XdndDrop,
                XdndEnter,
                XdndPosition,
                ..
            } = self.atoms;
            self.tell(XdndEnter, [DRAG_VERSION << VERSION_SHIFT, IMAGE, 0, 0])?;
            self.tell(XdndPosition, [0, x << 16 | y, 0, XdndActionCopy])?;
            let end = Instant::now() + PATIENCE;
            while Instant::now() < end {
                let Some(event) = self.connection.poll_for_event()? else {
                    thread::sleep(LOOK_AGAIN);
                    continue;
                };
                match event {
                    Event::ClientMessage(message) if message.type_ == self.atoms.XdndStatus => {
                        let takes = message.data.as_data32()[1] & 1 == 1;
                        println!("the window takes it: {takes}");
                        // Before the image has come, as a quick user does.
                        self.tell(XdndDrop, [0; 4])?;
                    }
                    Event::ClientMessage(message) if message.type_ == self.atoms.XdndFinished => {
                        let taken = message.data.as_data32()[1] & 1 == 1;
                        println!("the window has it: {taken}");
                        return Ok(());
                    }
                    Event::SelectionRequest(request) => self.promise(&request)?,
                    Event::PropertyNotify(event)
                        if event.state == Property::DELETE
                            && self.given_to == Some((event.window, event.atom)) =>
                    {
                        self.give_piece()?;
                    }
                    _ => {}
                }
            }
            Err("the window did not take it in time".into())
        }

        /// Tells the window a step of the drag, `rest` after who drags.
        fn tell(&self, step: Atom, rest: [u32; 4]) -> Outcome<()> {
            let [first, second, third, fourth] = rest;
            let data = [self.window, first, second, third, fourth];
            let message = ClientMessageEvent::new(32, self.target, step, data);
            let none = EventMask::NO_EVENT;
            self.connection
                .send_event(false, self.target, none, message)?;
            self.connection.flush()?;
            Ok(())
        }

        /// Says that the image comes in pieces, the first once the window
        /// has read this.
        fn promise(&mut self, request: &SelectionRequestEvent) -> Outcome<()> {
            let (window, property) = (request.requestor, request.property);
            let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
            self.connection.change_window_attributes(window, &watch)?;
            let length = [self.image.len() as u32];
            let (mode, incr) = (PropMode::REPLACE, self.atoms.INCR);
            self.connection
                .change_property32(mode, window, property, incr, &length)?;
            let answer = SelectionNotifyEvent {
                property,
                requestor: window,
                response_type: SELECTION_NOTIFY_EVENT,
                selection: request.selection,
                sequence: 0,
                target: request.target,
                time: request.time,
            };
            self.connection
                .send_event(false, window, EventMask::NO_EVENT, answer)?;
            self.connection.flush()?;
            self.given_to = Some((window, property));
            Ok(())
        }

        /// Gives the next piece, and an empty one after the last.
        fn give_piece(&mut self) -> Outcome<()> {
            let Some((window, property)) = self.given_to else {
                return Ok(());
            };
            let end = self.image.len().min(self.sent + PIECE);
            let piece = &self.image[self.sent..end];
            let (mode, kind) = (PropMode::REPLACE, self.atoms.IMAGE);
            self.connection
                .change_property8(mode, window, property, kind, piece)?;
            self.connection.flush()?;
            println!("gave {} bytes", piece.len());
            if piece.is_empty() {
                self.given_to = None;
            }
            self.sent = end;
            Ok(())
        }
    }

    // ====================================================================
    // Functions
    // ====================================================================

    /// A picture that does not compress, as the bytes of a PNG file.
    fn noise() -> Outcome<Vec<u8>> {
        let mut dots = 1_u32;
        let picture = RgbaImage::from_fn(IMAGE_SIDE, IMAGE_SIDE, |_, _| {
            // Xorshift: any sequence without a pattern will do.
            dots ^= dots << 13;
            dots ^= dots >> 17;
            dots ^= dots << 5;
            let [red, green, blue, _] = dots.to_ne_bytes();
            image::Rgba([red, green, blue, u8::MAX])
        });
        let mut file = Cursor::new(Vec::new());
        picture.write_to(&mut file, ImageFormat::Png)?;
        Ok(file.into_inner())
    }

    /// Serves what the desktop has on the bus until stopped.
    fn serve_desktop() -> Outcome<()> {
        let _connection = Builder::session()?
            .name(SERVICE)?
            .name(MANAGER)?
            .name(LOGIN)?
            .name(PORTAL)?
            .serve_at(PATH, Saver)?
            .serve_at(PORTAL_PATH, Portal)?
            .serve_at(MANAGER_PATH, Manager)?
            .serve_at(CLIENT_PATH, Client::default())?
            .serve_at(LOGIN_PATH, Login::default())?
            .build()?;
        println!("serves");
        loop {
            thread::park();
        }
    }

    /// Asks `window` to close.
    fn ask_to_close(window: u32) -> Outcome<()> {
        let (connection, _) = x11rb::connect(None)?;
        let atoms = Atoms::new(&connection)?.reply()?;
        let asked = [atoms.WM_DELETE_WINDOW, x11rb::CURRENT_TIME, 0, 0, 0];
        let message = ClientMessageEvent::new(32, window, atoms.WM_PROTOCOLS, asked);
        connection
            .send_event(false, window, EventMask::NO_EVENT, message)?
            .check()?;
        Ok(())
    }

    /// Says whether the X server's own screen saver comes on without input.
    fn watch_blanking() -> Outcome<()> {
        let (connection, screen) = x11rb::connect(None)?;
        let root = connection.setup().roots[screen].root;
        let (blanking, exposures) = (Blanking::NOT_PREFERRED, Exposures::ALLOWED);
        connection
            .set_screen_saver(IDLE_SECONDS, 0, blanking, exposures)?
            .check()?;
        let end = Instant::now() + WATCHED;
        let mut comes_on = false;
        while !comes_on && Instant::now() < end {
            thread::sleep(LOOK_AGAIN);
            let state = connection.screensaver_query_info(root)?.reply()?.state;
            comes_on = state == u8::from(State::ON);
        }
        // Out of the way of what is tried next.
        connection.set_screen_saver(0, 0, blanking, exposures)?;
        connection.force_screen_saver(ScreenSaver::RESET)?.check()?;
        println!("comes on: {comes_on}");
        Ok(())
    }

    pub(super) fn run() -> Outcome<()> {
        let arguments: Vec<String> = env::args().skip(1).collect();
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        match arguments[..] {
            ["blank"] => watch_blanking(),
            ["drag", window, x, y] => Source::open(window.parse()?)?.drag(x.parse()?, y.parse()?),
            ["close", window] => ask_to_close(window.parse()?),
            ["desktop"] => serve_desktop(),
            _ => Err(
                "usage: window_probe_peer blank | close WINDOW | desktop | drag WINDOW X Y".into(),
            ),
        }
    }
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    linux::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("only the scripts for Linux need it");
}
