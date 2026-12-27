//! Files and text dragged out of a window into other apps, by the XDND
//! protocol: the window under the pointer is told each step in a message,
//! and asks for what is dragged itself.
//!
//! The press that began it keeps the pointer on the window until its release,
//! wherever the pointer goes, so nothing needs to be grabbed.

use std::sync::Arc;

use x11rb::protocol::xinput::{ButtonPressEvent, ButtonReleaseEvent};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _, EventMask,
    PropMode, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent,
};
use x11rb::protocol::{Event, xproto};
use x11rb::wrapper::ConnectionExt as _;

use super::super::{CursorIcon, DragData, DragLabel, PointerButton, SystemError, WindowEvent};
use super::drag::{TAKES, tell_app};
use super::drag_icon::{DragIcon, IconSurface};
use super::state::{State, button_of};
use super::window::DRAG_VERSION;

// ========================================================================
// Constants
// ========================================================================

/// The key Escape, by the server's codes, whatever the layout.
const ESCAPE: u8 = 9;

/// Where the version of the protocol is in the message that files came.
const VERSION_SHIFT: u32 = 24;

/// How far a position on the desktop is shifted in an input event, which
/// counts in parts of a pixel.
const PIXEL_SHIFT: u32 = 16;

// ========================================================================
// Data Structures
// ========================================================================

/// What is dragged out of a window.
#[derive(Debug)]
pub(super) struct DragOut {
    /// What the app it is dropped on is given.
    contents: String,
    /// The label beside the pointer.
    icon: Option<Arc<IconSurface>>,
    /// The kinds it can ask for that as, three at most.
    kinds: Vec<u32>,
    /// When the pointer last did something, by the server's clock.
    time: u32,
    /// The window it comes from.
    source: u32,
    stage: Stage,
    /// The window under the pointer, where it takes drags at all.
    target: Option<Target>,
}

/// How far a drag has come.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// The button is held.
    Held,
    /// It was let go of, and the target has not said yet whether it takes
    /// what was dragged.
    Released,
    /// The target was given it, and may still ask for it.
    Dropped,
}

/// A window it is dragged over.
#[derive(Clone, Copy, Debug)]
struct Target {
    /// A place it is still to be told of, once it answered for the last.
    next: Option<u32>,
    /// Whether it said it takes what is dragged.
    takes: bool,
    /// Whether it still has to answer for the last place it was told.
    waiting: bool,
    window: u32,
}

// ========================================================================
// State Implementations
// ========================================================================

impl State {
    /// Has the press held on the window `source` drag `data` to other apps,
    /// with `label` beside the pointer; nothing when none is held any more.
    pub(super) fn drag_out(
        &mut self,
        source: u32,
        data: &DragData,
        label: &DragLabel,
    ) -> Option<DragIcon> {
        let time = self.held_since?;
        let selection = self.server.atoms.XdndSelection;
        self.server.ask(|connection| {
            connection.set_selection_owner(source, selection, time)?;
            Ok(())
        });
        let icon = self
            .open_icon(label)
            .inspect_err(|error| log::warn!("a drag has no label: {error}"))
            .ok()
            .map(Arc::new);
        // One dropped before may still be read, but not once this began.
        self.end_drag_out();
        self.drag_out = Some(DragOut {
            contents: data.contents(),
            icon: icon.clone(),
            kinds: self.server.atoms_of(data.kinds()),
            source,
            stage: Stage::Held,
            target: None,
            time,
        });
        self.shape_pointer(source, CursorIcon::Grabbing);
        // From here on the pointer is the drag's, and the app hears of it
        // again as of any other's.
        let release = WindowEvent::PointerButton(PointerButton::Left, false);
        self.tell(source, release);
        self.tell(source, WindowEvent::PointerLeft);
        icon.map(DragIcon)
    }

    /// The surface of `label`, beside the pointer.
    fn open_icon(&self, label: &DragLabel) -> Result<IconSurface, SystemError> {
        let server = &self.server;
        let pointer = server.connection.query_pointer(server.root)?.reply()?;
        IconSurface::open(server, label, (pointer.root_x, pointer.root_y))
    }

    /// Takes in `event` where it is about what is dragged out, and says
    /// whether it was.
    pub(super) fn follow_drag_out(&mut self, event: &Event) -> bool {
        if let Event::SelectionRequest(request) = event {
            self.lend_contents(request);
            return true;
        }
        if let Event::ClientMessage(message) = event {
            return self.follow_answer(message);
        }
        let held = self
            .drag_out
            .as_ref()
            .is_some_and(|out| out.stage == Stage::Held);
        if !held {
            return false;
        }
        match event {
            Event::KeyPress(key) if key.detail == ESCAPE => self.end_drag_out(),
            Event::XinputButtonRelease(event) => self.follow_release(event),
            Event::XinputMotion(event) => self.move_drag_out(event),
            Event::XinputButtonPress(_) | Event::XinputEnter(_) | Event::XinputLeave(_) => {}
            _ => return false,
        }
        true
    }

    /// The window something is dragged from, whose label is the window
    /// `icon`.
    pub(super) fn dragged_from(&self, icon: u32) -> Option<u32> {
        let out = self.drag_out.as_ref()?;
        let shown = out.icon.as_ref()?;
        (shown.id == icon).then_some(out.source)
    }

    /// Ends the drag out of a window that has closed.
    pub(super) fn drop_orphaned_drag(&mut self) {
        let source = self.drag_out.as_ref().map(|out| out.source);
        if source.is_some_and(|source| self.window(source).is_none()) {
            self.end_drag_out();
        }
    }

    /// Follows the pointer to where `event` has it, telling the window there.
    fn move_drag_out(&mut self, event: &ButtonPressEvent) {
        let pixel = |position: i32| (position >> PIXEL_SHIFT) as i16;
        let (x, y) = (pixel(event.root_x), pixel(event.root_y));
        let under = self.window_taking_drags(x, y);
        let Some(out) = &mut self.drag_out else {
            return;
        };
        if let Some(icon) = &out.icon {
            icon.follow(x, y);
        }
        out.time = event.time;
        let (source, before) = (out.source, out.target);
        let kinds = &out.kinds;
        let kind = |index: usize| kinds.get(index).copied().unwrap_or(x11rb::NONE);
        let kinds = [kind(0), kind(1), kind(2)];
        if before.map(|target| target.window) != under {
            out.target = under.map(|window| Target {
                next: None,
                takes: false,
                waiting: false,
                window,
            });
            let atoms = &self.server.atoms;
            self.server.ask(|_| {
                if let Some(before) = before {
                    tell_app(
                        &self.server,
                        before.window,
                        atoms.XdndLeave,
                        [source, 0, 0, 0, 0],
                    )?;
                }
                if let Some(window) = under {
                    let version = DRAG_VERSION << VERSION_SHIFT;
                    let [first, second, third] = kinds;
                    let data = [source, version, first, second, third];
                    tell_app(&self.server, window, atoms.XdndEnter, data)?;
                }
                Ok(())
            });
            self.shape_pointer(source, CursorIcon::Grabbing);
        }
        // Both halves of the place count from the desktop's corner.
        let place = u32::from(x as u16) << PIXEL_SHIFT | u32::from(y as u16);
        if let Some(target) = self.drag_out.as_mut().and_then(|out| out.target.as_mut()) {
            target.next = Some(place);
        }
        self.tell_place();
    }

    /// Tells the window under the pointer the last place it was not told,
    /// once it has answered for the one before.
    fn tell_place(&mut self) {
        let Some(out) = &mut self.drag_out else {
            return;
        };
        let (source, time) = (out.source, out.time);
        let Some(target) = out.target.as_mut().filter(|target| !target.waiting) else {
            return;
        };
        let Some(place) = target.next.take() else {
            return;
        };
        target.waiting = true;
        let window = target.window;
        let atoms = &self.server.atoms;
        let data = [source, 0, place, time, atoms.XdndActionCopy];
        self.server
            .ask(|_| tell_app(&self.server, window, atoms.XdndPosition, data));
    }

    /// Takes in what the window under the pointer answered in `message`, and
    /// says whether it was an answer.
    fn follow_answer(&mut self, message: &ClientMessageEvent) -> bool {
        let atoms = self.server.atoms;
        if message.type_ != atoms.XdndStatus && message.type_ != atoms.XdndFinished {
            return false;
        }
        let [window, flags, ..] = message.data.as_data32();
        let Some(out) = &mut self.drag_out else {
            return true;
        };
        // One the pointer has left may still answer.
        let Some(target) = out.target.as_mut().filter(|target| target.window == window) else {
            return true;
        };
        if message.type_ == atoms.XdndFinished {
            if out.stage == Stage::Dropped {
                self.drag_out = None;
            }
            return true;
        }
        target.waiting = false;
        target.takes = flags & TAKES != 0;
        let (source, takes) = (out.source, target.takes);
        match out.stage {
            Stage::Dropped => {}
            Stage::Held => {
                self.shape_pointer(
                    source,
                    match takes {
                        true => CursorIcon::Copy,
                        false => CursorIcon::NoDrop,
                    },
                );
                self.tell_place();
            }
            Stage::Released => self.drop_drag_out(),
        }
        true
    }

    /// Follows a button let go of: the left one drops what is dragged.
    fn follow_release(&mut self, event: &ButtonReleaseEvent) {
        if button_of(event.detail) != PointerButton::Left {
            return;
        }
        self.held_since = None;
        let Some(out) = &mut self.drag_out else {
            return;
        };
        out.time = event.time;
        out.stage = Stage::Released;
        if let Some(icon) = out.icon.take() {
            icon.end();
        }
        let source = out.source;
        let is_answered = out.target.is_none_or(|target| !target.waiting);
        self.restore_pointer(source);
        // Else its answer drops them.
        if is_answered {
            self.drop_drag_out();
        }
    }

    /// Gives what is dragged to the window under the pointer, or ends the drag
    /// where that takes none.
    fn drop_drag_out(&mut self) {
        let Some(out) = &mut self.drag_out else {
            return;
        };
        let Some(target) = out.target.filter(|target| target.takes) else {
            self.end_drag_out();
            return;
        };
        out.stage = Stage::Dropped;
        let data = [out.source, 0, out.time, 0, 0];
        let atoms = &self.server.atoms;
        self.server
            .ask(|_| tell_app(&self.server, target.window, atoms.XdndDrop, data));
    }

    /// Ends the drag with nothing dropped.
    fn end_drag_out(&mut self) {
        let Some(out) = self.drag_out.take() else {
            return;
        };
        if let Some(icon) = &out.icon {
            icon.end();
        }
        if let Some(target) = out.target {
            let atoms = &self.server.atoms;
            let data = [out.source, 0, 0, 0, 0];
            self.server
                .ask(|_| tell_app(&self.server, target.window, atoms.XdndLeave, data));
        }
        self.restore_pointer(out.source);
    }

    /// Answers another app's `request` for what is dragged.
    fn lend_contents(&self, request: &SelectionRequestEvent) {
        let atoms = &self.server.atoms;
        // Old apps leave the property's name out and mean the kind's.
        let property = match request.property {
            x11rb::NONE => request.target,
            property => property,
        };
        let out = self
            .drag_out
            .as_ref()
            .filter(|_| request.selection == atoms.XdndSelection);
        let requestor = request.requestor;
        self.server.ask(|connection| {
            let property = match out {
                Some(out) if out.kinds.contains(&request.target) => {
                    let kind = request.target;
                    let contents = out.contents.as_bytes();
                    connection.change_property8(
                        PropMode::REPLACE,
                        requestor,
                        property,
                        kind,
                        contents,
                    )?;
                    property
                }
                Some(out) if request.target == atoms.TARGETS => {
                    let mut kinds = out.kinds.clone();
                    kinds.push(atoms.TARGETS);
                    let kind = AtomEnum::ATOM;
                    connection.change_property32(
                        PropMode::REPLACE,
                        requestor,
                        property,
                        kind,
                        &kinds,
                    )?;
                    property
                }
                Some(_) | None => x11rb::NONE,
            };
            let answer = SelectionNotifyEvent {
                property,
                requestor,
                response_type: SELECTION_NOTIFY_EVENT,
                selection: request.selection,
                sequence: 0,
                target: request.target,
                time: request.time,
            };
            connection.send_event(false, requestor, EventMask::NO_EVENT, answer)?;
            Ok(())
        });
    }

    /// The innermost window at `x`, `y` on the desktop that takes drags.
    fn window_taking_drags(&self, x: i16, y: i16) -> Option<u32> {
        let server = &self.server;
        let mut window = server.root;
        loop {
            let asked = server
                .connection
                .translate_coordinates(server.root, window, x, y);
            window = asked.ok()?.reply().ok()?.child;
            if window == x11rb::NONE {
                return None;
            }
            if !server.numbers(window, server.atoms.XdndAware).is_empty() {
                return Some(window);
            }
        }
    }

    /// Shows the pointer as `cursor` while it is held on the window `source`.
    fn shape_pointer(&self, source: u32, cursor: CursorIcon) {
        let Some(cursor) = self.server.cursor(cursor) else {
            return;
        };
        let shown = ChangeWindowAttributesAux::new().cursor(cursor);
        self.server.ask(|connection| {
            xproto::change_window_attributes(connection, source, &shown)?;
            Ok(())
        });
    }

    /// Shows the pointer over the window `source` as the app has it again.
    fn restore_pointer(&self, source: u32) {
        if let Some(window) = self.window(source) {
            let cursor = window.status().cursor;
            self.shape_pointer(source, cursor);
        }
    }
}
