//! Input methods over XIM, the protocol every one speaks on X11. Each key
//! goes to the input method first, which types text, shows what it is
//! composing, or hands the key back.

use std::collections::HashMap;
use std::env;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    ChangeWindowAttributesAux, ConnectionExt as _, EventMask, KEY_PRESS_EVENT, KeyPressEvent,
};
use xim::x11rb::X11rbClient;
use xim::{
    AHashMap, AttributeName, Client as _, ClientCore as _, ClientError, ClientHandler, Feedback,
    ForwardEventFlag, InputStyle, InputStyleList, Point, PreeditDrawStatus, Request,
};

use super::super::{ImeEvent, PhysicalPosition, SystemError};
use super::server::Server;

// ========================================================================
// Constants
// ========================================================================

/// The environment variable that names the user's input method, and what
/// comes before the name.
const METHOD_VARIABLE: &str = "XMODIFIERS";
const METHOD_PREFIX: &str = "@im=";

/// The environment variables that say the user's language, the first set
/// one counting, and the language when none is.
const LANGUAGE_VARIABLES: [&str; 3] = ["LC_ALL", "LC_CTYPE", "LANG"];
const DEFAULT_LANGUAGE: &str = "en_US";

/// What an input method answers for text of any length.
const NO_LIMIT: i32 = -1;

/// The bit of an event sent by an app rather than the server.
const SENT: u8 = 0x80;

/// How an input method shows what it composes: in the window, else in a
/// window of its own.
const IN_WINDOW: InputStyle = InputStyle::PREEDIT_CALLBACKS.union(InputStyle::STATUS_NOTHING);
const BESIDE_WINDOW: InputStyle = InputStyle::PREEDIT_NOTHING.union(InputStyle::STATUS_NOTHING);

// ========================================================================
// Data Structures
// ========================================================================

/// Whether and where a window takes composed text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct TextWish {
    pub(super) allowed: bool,
    /// Where the text goes: what is composed is listed under it.
    pub(super) spot: PhysicalPosition<i16>,
}

/// The line to the user's input method.
pub(super) struct TextInput {
    /// The window text is composed in now.
    active: Option<u32>,
    client: Option<Line>,
    dialog: Dialog,
    /// The window of the input method, gone when it is.
    owner: Option<u32>,
    server: Arc<Server>,
    /// Where the input method was last told the text goes.
    told_spot: Option<PhysicalPosition<i16>>,
}

/// The connection to an input method.
type Line = X11rbClient<Arc<Server>>;

/// How far the talk with an input method has come and what it said.
#[derive(Debug)]
struct Dialog {
    /// What it is composing.
    composed: Vec<char>,
    /// Its name for each window text was composed in.
    contexts: HashMap<u32, u16>,
    /// The window it is asked to name.
    entering: Option<u32>,
    /// Which events it wants, as bits.
    forwarded: u32,
    /// Its own name, once it is ready.
    method: Option<u16>,
    /// What it said and is still to be handed on.
    said: Vec<Said>,
    /// How it shows what it composes.
    style: InputStyle,
}

/// Something an input method said.
#[derive(Debug)]
pub(super) enum Said {
    /// Something for the window text is composed in.
    Event(ImeEvent),
    /// It has no use for this key.
    Key(KeyPressEvent),
}

// ========================================================================
// TextInput Implementations
// ========================================================================

impl TextInput {
    /// The line to the input method running now, if one is.
    pub(super) fn new(server: &Arc<Server>) -> Self {
        let mut input = Self {
            active: None,
            client: None,
            dialog: Dialog::default(),
            owner: None,
            server: Arc::clone(server),
            told_spot: None,
        };
        input.connect();
        input
    }

    /// Reaches the input method, if there is one and it was not yet. Without
    /// one, keys type on their own.
    pub(super) fn connect(&mut self) {
        if self.client.is_some() {
            return;
        }
        let Some(name) = method_name() else {
            return;
        };
        match self.reach(&name) {
            Ok(client) => self.client = client,
            Err(error) => log::warn!("no input method composes text: {error}"),
        }
    }

    /// The line to the input method `name`, `None` when it does not run.
    fn reach(&mut self, name: &str) -> Result<Option<Line>, SystemError> {
        let connection = &self.server.connection;
        let selection = format!("@server={name}");
        let selection = connection.intern_atom(false, selection.as_bytes())?;
        let owner = connection
            .get_selection_owner(selection.reply()?.atom)?
            .reply()?
            .owner;
        if owner == x11rb::NONE {
            return Ok(None);
        }
        let watched = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        connection.change_window_attributes(owner, &watched)?;
        let client = X11rbClient::init(Arc::clone(&self.server), self.server.screen, Some(name))?;
        self.owner = Some(owner);
        Ok(Some(client))
    }

    /// Notes that the window `id` is gone: the input method's own, or one
    /// text was composed in.
    pub(super) fn forget(&mut self, id: u32) {
        if self.owner == Some(id) {
            self.hang_up();
            return;
        }
        if self.active == Some(id) {
            self.stop();
        }
        if self.dialog.entering == Some(id) {
            self.dialog.entering = None;
        }
        if let Some(context) = self.dialog.contexts.remove(&id) {
            self.send(|client, method| client.destroy_ic(method, context));
        }
    }

    /// Takes `event` when it is the input method's, or a key for it, and
    /// says whether it did.
    pub(super) fn filter(&mut self, event: &Event) -> bool {
        let Some(client) = &mut self.client else {
            return false;
        };
        let dialog = &mut self.dialog;
        // The library panics on text it cannot decode, which is no reason for
        // the app to go down. Both halves are let go of after that.
        let filtered = catch_unwind(AssertUnwindSafe(|| client.filter_event(event, dialog)));
        match filtered {
            Ok(Ok(true)) => return true,
            Ok(Ok(false)) => {}
            Ok(Err(error)) => {
                log::warn!("the input method was not understood: {error}");
                return true;
            }
            Err(_) => {
                log::warn!("the input method sent text that cannot be read, and is let go of");
                self.hang_up();
                return true;
            }
        }
        let (Event::KeyPress(key) | Event::KeyRelease(key)) = event else {
            return false;
        };
        let wanted = match key.response_type & !SENT {
            KEY_PRESS_EVENT => EventMask::KEY_PRESS,
            _ => EventMask::KEY_RELEASE,
        };
        let context = self.active.filter(|active| *active == key.event);
        let context = context.and_then(|window| self.dialog.contexts.get(&window).copied());
        let Some(context) = context.filter(|_| self.dialog.forwarded & u32::from(wanted) != 0)
        else {
            return false;
        };
        self.send(|client, method| {
            client.forward_event(method, context, ForwardEventFlag::empty(), key)
        })
    }

    /// Takes out what the input method said, and the window it is for.
    pub(super) fn take_said(&mut self) -> (Option<u32>, Vec<Said>) {
        (self.active, std::mem::take(&mut self.dialog.said))
    }

    /// Tells the input method where text goes now: into the window `focus`
    /// names, as that wishes.
    pub(super) fn follow(&mut self, focus: Option<(u32, TextWish)>) {
        let wanted = focus.filter(|(_, wish)| wish.allowed);
        let window = wanted.map(|(window, _)| window);
        if self.active.is_some() && self.active != window {
            self.stop();
        }
        let Some((window, wish)) = wanted else {
            return;
        };
        if self.active.is_none() {
            self.start(window, wish);
        }
        if self.active == Some(window) && self.told_spot != Some(wish.spot) {
            self.told_spot = Some(wish.spot);
            if let Some(context) = self.dialog.contexts.get(&window).copied() {
                self.send(|client, method| {
                    let attributes = client
                        .build_ic_attributes()
                        .nested_list(AttributeName::PreeditAttributes, |list| {
                            list.push(AttributeName::SpotLocation, point(wish.spot));
                        })
                        .build();
                    client.set_ic_values(method, context, attributes)
                });
            }
        }
    }

    /// Has text composed in `window`, once the input method knows it.
    fn start(&mut self, window: u32, wish: TextWish) {
        if let Some(context) = self.dialog.contexts.get(&window).copied() {
            if self.send(|client, method| client.set_focus(method, context)) {
                self.active = Some(window);
                self.told_spot = None;
                self.dialog.said.push(Said::Event(ImeEvent::Enabled));
            }
        } else if self.dialog.entering.is_none() {
            let style = self.dialog.style;
            let asked = self.send(|client, method| {
                let attributes = client
                    .build_ic_attributes()
                    .push(AttributeName::InputStyle, style)
                    .push(AttributeName::ClientWindow, window)
                    .push(AttributeName::FocusWindow, window)
                    .nested_list(AttributeName::PreeditAttributes, |list| {
                        list.push(AttributeName::SpotLocation, point(wish.spot));
                    })
                    .build();
                client.create_ic(method, attributes)
            });
            if asked {
                self.dialog.entering = Some(window);
            }
        }
    }

    /// Has no more text composed in the window it was, and drops what was.
    /// What this says is for that window, so it is told at once.
    fn stop(&mut self) {
        let Some(window) = self.active.take() else {
            return;
        };
        self.dialog.clear();
        self.dialog.said.push(Said::Event(ImeEvent::Disabled));
        if let Some(context) = self.dialog.contexts.get(&window).copied() {
            self.send(|client, method| {
                client.send_req(Request::ResetIc {
                    input_context_id: context,
                    input_method_id: method,
                })?;
                client.unset_focus(method, context)
            });
        }
    }

    /// Forgets an input method that is gone.
    fn hang_up(&mut self) {
        self.stop();
        self.client = None;
        self.owner = None;
        self.dialog = Dialog {
            said: std::mem::take(&mut self.dialog.said),
            ..Dialog::default()
        };
    }

    /// Says something to the input method by `send`, and whether that went
    /// out: not before it is ready.
    fn send(&mut self, send: impl FnOnce(&mut Line, u16) -> Result<(), ClientError>) -> bool {
        let (Some(client), Some(method)) = (&mut self.client, self.dialog.method) else {
            return false;
        };
        send(client, method)
            .inspect_err(|error| log::warn!("the input method was not told: {error}"))
            .is_ok()
    }
}

// ========================================================================
// Dialog Implementations
// ========================================================================

impl Default for Dialog {
    fn default() -> Self {
        Self {
            composed: Vec::new(),
            contexts: HashMap::new(),
            entering: None,
            forwarded: 0,
            method: None,
            said: Vec::new(),
            style: BESIDE_WINDOW,
        }
    }
}

impl Dialog {
    /// Notes that nothing is composed any more, telling the window if
    /// something was.
    fn clear(&mut self) {
        if !self.composed.is_empty() {
            self.composed.clear();
            self.show(0);
        }
    }

    /// Replaces `length` characters of what is composed from the `first` on
    /// with `text`, and puts the caret before the `caret`th.
    fn compose(&mut self, first: i32, length: i32, text: &str, caret: i32) {
        let count = self.composed.len();
        let index = |number: i32| usize::try_from(number).unwrap_or(0).min(count);
        let first = index(first);
        let end = index(length).saturating_add(first).min(count);
        self.composed.splice(first..end, text.chars());
        self.show(usize::try_from(caret).unwrap_or(0));
    }

    /// Tells the window what is composed, with the caret before the
    /// `caret`th character.
    fn show(&mut self, caret: usize) {
        let text: String = self.composed.iter().collect();
        let before: usize = self.composed.iter().take(caret).map(|c| c.len_utf8()).sum();
        let cursor = (!text.is_empty()).then_some((before, before));
        self.said
            .push(Said::Event(ImeEvent::Preedit { cursor, text }));
    }
}

impl ClientHandler<Line> for Dialog {
    fn handle_connect(&mut self, client: &mut Line) -> Result<(), ClientError> {
        client.open(&language())
    }

    fn handle_open(&mut self, client: &mut Line, method: u16) -> Result<(), ClientError> {
        client.get_im_values(method, &[AttributeName::QueryInputStyle])
    }

    fn handle_get_im_values(
        &mut self,
        _: &mut Line,
        method: u16,
        attributes: AHashMap<AttributeName, Vec<u8>>,
    ) -> Result<(), ClientError> {
        let styles = attributes
            .get(&AttributeName::QueryInputStyle)
            .map(|styles| xim::read::<InputStyleList>(styles))
            .transpose()?;
        let in_window = styles.is_some_and(|list| list.styles.contains(&IN_WINDOW));
        self.style = match in_window {
            true => IN_WINDOW,
            false => BESIDE_WINDOW,
        };
        self.method = Some(method);
        Ok(())
    }

    fn handle_create_ic(&mut self, _: &mut Line, _: u16, context: u16) -> Result<(), ClientError> {
        if let Some(window) = self.entering.take() {
            self.contexts.insert(window, context);
        }
        Ok(())
    }

    fn handle_set_event_mask(
        &mut self,
        _: &mut Line,
        _: u16,
        _: u16,
        forwarded: u32,
        _: u32,
    ) -> Result<(), ClientError> {
        self.forwarded = forwarded;
        Ok(())
    }

    fn handle_forward_event(
        &mut self,
        _: &mut Line,
        _: u16,
        _: u16,
        _: ForwardEventFlag,
        event: KeyPressEvent,
    ) -> Result<(), ClientError> {
        self.said.push(Said::Key(event));
        Ok(())
    }

    fn handle_commit(
        &mut self,
        _: &mut Line,
        _: u16,
        _: u16,
        text: &str,
    ) -> Result<(), ClientError> {
        self.clear();
        self.said
            .push(Said::Event(ImeEvent::Commit(text.to_owned())));
        Ok(())
    }

    fn handle_preedit_start(
        &mut self,
        client: &mut Line,
        method: u16,
        context: u16,
    ) -> Result<(), ClientError> {
        client.send_req(Request::PreeditStartReply {
            input_context_id: context,
            input_method_id: method,
            return_value: NO_LIMIT,
        })
    }

    fn handle_preedit_draw(
        &mut self,
        _: &mut Line,
        _: u16,
        _: u16,
        caret: i32,
        first: i32,
        length: i32,
        status: PreeditDrawStatus,
        text: &str,
        _: Vec<Feedback>,
    ) -> Result<(), ClientError> {
        let text = match status.contains(PreeditDrawStatus::NO_STRING) {
            true => "",
            false => text,
        };
        self.compose(first, length, text, caret);
        Ok(())
    }

    fn handle_preedit_done(&mut self, _: &mut Line, _: u16, _: u16) -> Result<(), ClientError> {
        self.clear();
        Ok(())
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The name of the user's input method, if the desktop set one.
fn method_name() -> Option<String> {
    let modifiers = env::var(METHOD_VARIABLE).ok()?;
    let name = modifiers.strip_prefix(METHOD_PREFIX)?;
    (!name.is_empty() && name != "none").then(|| name.to_owned())
}

/// The user's language, as input methods name it: without the encoding.
fn language() -> String {
    LANGUAGE_VARIABLES
        .into_iter()
        .find_map(|variable| env::var(variable).ok().filter(|value| !value.is_empty()))
        .and_then(|value| Some(value.split(['.', '@']).next()?.to_owned()))
        .filter(|language| !matches!(language.as_str(), "C" | "POSIX"))
        .unwrap_or_else(|| DEFAULT_LANGUAGE.to_owned())
}

/// `spot` as input methods take it.
fn point(spot: PhysicalPosition<i16>) -> Point {
    Point {
        x: spot.x,
        y: spot.y,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn preedit(text: &str, cursor: Option<(usize, usize)>) -> ImeEvent {
        ImeEvent::Preedit {
            cursor,
            text: text.to_owned(),
        }
    }

    #[test]
    fn test_what_is_composed_is_changed_in_part_and_gone_once() {
        let mut dialog = Dialog::default();
        let mut told = |change: &dyn Fn(&mut Dialog)| {
            change(&mut dialog);
            let said = dialog.said.drain(..).filter_map(|said| match said {
                Said::Event(event) => Some(event),
                Said::Key(_) => None,
            });
            said.collect::<Vec<_>>()
        };
        assert_eq!(
            told(&|dialog| dialog.compose(0, 0, "vie", 3)),
            [preedit("vie", Some((3, 3)))]
        );
        assert_eq!(
            told(&|dialog| dialog.compose(2, 1, "\u{1ec7}t", 3)),
            [preedit("vi\u{1ec7}t", Some((5, 5)))],
            "the caret counts bytes"
        );
        assert_eq!(
            told(&|dialog| dialog.compose(9, 9, "!", 9)),
            [preedit("vi\u{1ec7}t!", Some((7, 7)))],
            "a change past the end is one at the end"
        );
        assert_eq!(told(&|dialog| dialog.clear()), [preedit("", None)]);
        assert_eq!(told(&|dialog| dialog.clear()), []);
    }
}
