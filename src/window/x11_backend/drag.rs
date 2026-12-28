//! Files and text dragged over a window from other apps, and dropped on it,
//! by the XDND protocol: the app they come from tells each step in a message.

use x11rb::errors::ConnectionError;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, SelectionNotifyEvent,
};

use super::super::linux::kind_wanted;
use super::super::{DragData, PhysicalPosition, WindowEvent};
use super::server::Server;
use super::state::State;

// ========================================================================
// Constants
// ========================================================================

/// In the message that a drag came, the bit saying their kinds are too many
/// for it and stand in a property instead.
const HAS_LIST_OF_KINDS: u32 = 1;

/// In the answer to a step, the bit that takes what is dragged.
pub(super) const TAKES: u32 = 1;

/// In the answer to a step, the bit asking to be told every one.
const WANTS_EVERY_STEP: u32 = 2;

/// In the answer to a drop, the bit saying it was taken.
const TAKEN: u32 = 1;

/// The most of what is dragged in that is read, a guard against an app that
/// never ends.
const MOST_BYTES: usize = 64 * 1024 * 1024;

// ========================================================================
// Data Structures
// ========================================================================

/// Something dragged over a window.
#[derive(Debug)]
pub(super) struct DragOver {
    /// What it holds, once that came: `Some(None)` when that is nothing.
    contents: Option<Option<DragData>>,
    /// Whether it was dropped; what it holds may come after.
    dropped: bool,
    /// Whether what it holds was asked for.
    is_asked: bool,
    /// The kind to ask for it as, if a window takes any it has.
    kind: Option<Kind>,
    /// What has come of it, while it comes piece by piece.
    pieces: Option<Vec<u8>>,
    /// The window it comes from.
    source: u32,
    /// The window it is over.
    window: u32,
}

/// A kind of data, by its name and its atom.
#[derive(Clone, Copy, Debug)]
struct Kind {
    atom: Atom,
    name: &'static str,
}

// ========================================================================
// State Implementations
// ========================================================================

impl State {
    /// Follows the step of a drag `message` tells, and says whether it was
    /// one.
    pub(super) fn follow_drag(&mut self, message: &ClientMessageEvent) -> bool {
        let atoms = self.server.atoms;
        let data = message.data.as_data32();
        let kind = message.type_;
        if kind == atoms.XdndEnter {
            self.start_drag(message.window, data);
        } else if kind == atoms.XdndPosition {
            self.move_drag(data);
        } else if kind == atoms.XdndLeave {
            self.cancel_drag();
        } else if kind == atoms.XdndDrop {
            if let Some(drag) = &mut self.drag {
                drag.dropped = true;
                // Nothing to wait for when it brings nothing taken here.
                if !drag.is_asked {
                    drag.contents.get_or_insert_default();
                }
            }
            self.finish_drop();
        } else {
            return false;
        }
        true
    }

    /// Takes what is dragged, which `event` says has come.
    pub(super) fn read_drag(&mut self, event: &SelectionNotifyEvent) {
        let atoms = self.server.atoms;
        let Some(drag) = &mut self.drag else {
            return;
        };
        if event.selection != atoms.XdndSelection || event.requestor != drag.window {
            return;
        }
        let given = match event.property {
            x11rb::NONE => None,
            property => self.server.property(drag.window, property).ok(),
        };
        // What is too large for one property comes piece by piece, the next
        // once the last is deleted.
        let is_first_of_many = given
            .as_ref()
            .is_some_and(|given| given.type_ == atoms.INCR);
        drag.pieces = is_first_of_many.then(Vec::new);
        let window = drag.window;
        self.server.ask(|connection| {
            connection.delete_property(window, atoms.XdndSelection)?;
            Ok(())
        });
        if is_first_of_many {
            return;
        }
        let text_kinds = [atoms.UTF8_STRING, AtomEnum::STRING.into()];
        let is_known = |kind: &Kind, type_| type_ == kind.atom || text_kinds.contains(&type_);
        let contents = drag
            .kind
            .zip(given)
            .filter(|(kind, given)| is_known(kind, given.type_))
            .and_then(|(kind, given)| DragData::read(kind.name, &given.value));
        self.take_contents(contents);
    }

    /// Takes the next piece of what is dragged over `window`, an empty one
    /// after the last.
    pub(super) fn read_drag_piece(&mut self, window: u32) {
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.window == window) else {
            return;
        };
        let (Some(pieces), Some(kind)) = (&mut drag.pieces, drag.kind) else {
            return;
        };
        let name = self.server.atoms.XdndSelection;
        let piece = match self.server.property(window, name) {
            Ok(given) => given.value,
            Err(error) => {
                log::warn!("what is dragged is not all known: {error}");
                Vec::new()
            }
        };
        self.server.ask(|connection| {
            connection.delete_property(window, name)?;
            Ok(())
        });
        pieces.extend_from_slice(&piece);
        if piece.is_empty() || pieces.len() > MOST_BYTES {
            let contents = DragData::read(kind.name, pieces);
            drag.pieces = None;
            self.take_contents(contents);
        }
    }

    /// Tells the window what is dragged over it, now that it has come.
    fn take_contents(&mut self, contents: Option<DragData>) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        let window = drag.window;
        drag.contents = Some(contents.clone());
        for event in contents.into_iter().flat_map(DragData::hovered) {
            self.tell(window, event);
        }
        self.finish_drop();
    }

    /// Notes what came over `window`, by the `data` of the message.
    fn start_drag(&mut self, window: u32, data: [u32; 5]) {
        self.cancel_drag();
        let [source, flags, first, second, third] = data;
        let atoms = &self.server.atoms;
        let kinds = match flags & HAS_LIST_OF_KINDS {
            0 => vec![first, second, third],
            _ => self.server.numbers(source, atoms.XdndTypeList),
        };
        let atom_of = |name: &str| self.server.atoms_of(&[name]).first().copied();
        let is_offered = |name: &str| atom_of(name).is_some_and(|atom| kinds.contains(&atom));
        let kind =
            kind_wanted(is_offered).and_then(|name| atom_of(name).map(|atom| Kind { atom, name }));
        self.drag = Some(DragOver {
            contents: None,
            dropped: false,
            is_asked: false,
            kind,
            pieces: None,
            source,
            window,
        });
    }

    /// Follows the pointer to the place in `data`, and answers whether it
    /// may be dropped there.
    fn move_drag(&mut self, data: [u32; 5]) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        let [_, _, place, time, _] = data;
        let (window, source, kind) = (drag.window, drag.source, drag.kind);
        let asked = kind.filter(|_| !drag.is_asked);
        drag.is_asked |= kind.is_some();
        let server = &self.server;
        let atoms = &server.atoms;
        server.ask(|connection| {
            if let Some(kind) = asked {
                connection.convert_selection(
                    window,
                    atoms.XdndSelection,
                    kind.atom,
                    atoms.XdndSelection,
                    time,
                )?;
            }
            let (flags, action) = match kind.is_some() {
                true => (TAKES | WANTS_EVERY_STEP, atoms.XdndActionCopy),
                false => (WANTS_EVERY_STEP, x11rb::NONE),
            };
            tell_app(
                server,
                source,
                atoms.XdndStatus,
                [window, flags, 0, 0, action],
            )
        });
        if kind.is_some()
            && let Some(surface) = self.window(window)
        {
            // Both halves of the place count from the desktop's corner.
            let corner = surface.status().position;
            let (x, y) = ((place >> 16) as u16, place as u16);
            let position = PhysicalPosition::new(
                f64::from(i32::from(x) - corner.x),
                f64::from(i32::from(y) - corner.y),
            );
            self.tell(window, WindowEvent::PointerMoved(position));
        }
    }

    /// Hands what was dropped to its window, once both the drop and what it
    /// holds have come.
    fn finish_drop(&mut self) {
        let ready = |drag: &mut DragOver| drag.dropped && drag.contents.is_some();
        let Some(drag) = self.drag.take_if(ready) else {
            return;
        };
        let contents = drag.contents.flatten();
        let server = &self.server;
        let atoms = &server.atoms;
        server.ask(|_| {
            let (flags, action) = match contents.is_some() {
                true => (TAKEN, atoms.XdndActionCopy),
                false => (0, x11rb::NONE),
            };
            let data = [drag.window, flags, action, 0, 0];
            tell_app(server, drag.source, atoms.XdndFinished, data)
        });
        for event in contents.into_iter().flat_map(DragData::dropped) {
            self.tell(drag.window, event);
        }
        // The pointer itself says where it is next.
        if drag.kind.is_some() {
            self.tell(drag.window, WindowEvent::PointerLeft);
        }
    }

    /// Lets go of what went elsewhere.
    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take()
            && drag.kind.is_some()
        {
            self.tell(drag.window, WindowEvent::FileHoverCancelled);
            self.tell(drag.window, WindowEvent::PointerLeft);
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Tells `app`, the window at the other end of a drag, a step of `kind`.
pub(super) fn tell_app(
    server: &Server,
    app: u32,
    kind: u32,
    data: [u32; 5],
) -> Result<(), ConnectionError> {
    let message = ClientMessageEvent::new(32, app, kind, data);
    server
        .connection
        .send_event(false, app, EventMask::NO_EVENT, message)?;
    Ok(())
}
