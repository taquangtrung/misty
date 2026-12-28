//! Which control of a tree has the keyboard: the focus an app asks for, the
//! traps of modal layers and popups, and the hint labels.

use super::super::super::app::focus::FocusId;
use super::super::super::app::frame::Frame;
use super::super::super::app::widget::Widget;
use super::super::super::base::geometry::Rect;
use super::super::super::base::theme::Theme;
use super::super::node::layer_id;
use super::super::region::region_id;
use super::flatten::scoped;
use super::{Flat, FlatKind, HINTS, Store, subtree_ids};

// ========================================================================
// Store Implementations
// ========================================================================

impl Store {
    /// Gives the keyboard where the app asked ([`Store::request_focus`]):
    /// to the element of `flat` with that id when it takes the keyboard,
    /// else to the first tab stop inside it, unless the keyboard is
    /// inside it already. Keeps the request for after the frame's drawing
    /// when the element's stops are not registered yet, unless `last`;
    /// drops it, warning, when no element has the id or nothing inside it
    /// takes the keyboard.
    pub(super) fn settle_requested_focus<A>(&mut self, flat: &[Flat<'_, A>], last: bool) {
        let Some(name) = self.pending_focus.clone() else {
            return;
        };
        let target = scoped(self.scope, FocusId::new(&name));
        let Some(index) = flat.iter().position(|node| node.id == target) else {
            self.pending_focus = None;
            log::warn!(
                "AppCx::focus({name:?}): no element of the window has this id; give the element \
                 `.id({name:?})`"
            );
            return;
        };
        let inside = subtree_ids(flat, index);
        if self
            .focus
            .focused()
            .is_some_and(|id| self.focus.is_inside_any(id, &inside))
        {
            self.pending_focus = None;
            return;
        }
        let stop = self
            .focus
            .tab_stops()
            .into_iter()
            .find(|id| self.focus.is_inside_any(*id, &inside));
        match (stop, last) {
            (Some(stop), _) => {
                self.pending_focus = None;
                self.focus.focus(stop);
            }
            (None, false) => {}
            (None, true) => {
                self.pending_focus = None;
                log::warn!(
                    "AppCx::focus({name:?}): nothing in the element takes the keyboard (or an open \
                     trap keeps it out); give it a control or close the trap first"
                );
            }
        }
    }

    /// Moves the keyboard `delta` tab stops on, as Tab and Shift+Tab do.
    pub(crate) fn move_focus(&mut self, delta: isize) {
        self.focus.move_focus(delta);
    }

    /// Asks to give the keyboard to the element with the id `name` when
    /// the window is next drawn, as [`AppCx::focus`] describes.
    pub(crate) fn request_focus(&mut self, name: String) {
        self.pending_focus = Some(name);
    }

    /// Takes the keyboard from every element, dropping a focus asked for
    /// and not yet given.
    pub(crate) fn blur(&mut self) {
        self.pending_focus = None;
        self.focus.blur();
    }

    /// Asks for hint labels over the controls the window next draws, as
    /// [`AppCx::show_hints`] describes.
    pub(crate) fn request_hints(&mut self) {
        self.hints_asked = true;
    }

    /// Puts the hint labels asked for over what this frame described to
    /// screen readers as clickable or taking text, within `bounds` and
    /// left in reach by the topmost modal layer, and draws the labels
    /// showing, with their screen reader node.
    pub(super) fn draw_hints(&mut self, frame: &mut Frame, bounds: Rect, theme: &Theme) {
        if std::mem::take(&mut self.hints_asked) {
            let (targets, rects): (Vec<(FocusId, bool)>, Vec<Rect>) = frame
                .hint_targets(self.access_covered)
                .into_iter()
                .filter(|(_, rect, _)| rect.width > 0.0 && rect.height > 0.0)
                .filter(|(_, rect, _)| rect.intersection(&bounds).is_some())
                .map(|(id, rect, clicks)| ((id, clicks), rect))
                .unzip();
            self.hint_targets = targets;
            self.hints.show(rects);
        }
        self.hints.draw(frame, bounds, theme);
        self.hints.access(frame, scoped(self.scope, HINTS), theme);
    }

    /// Tells every kept widget of `flat` whether it has the keyboard.
    pub(super) fn sync_focus_states<A>(&mut self, flat: &[Flat<'_, A>]) {
        for node in flat {
            let region = region_id(node.id);
            if let Some(widget) = self.widgets.stored_mut(region) {
                widget.set_focused(self.focus.is_focused(region));
            }
            let Some(widget) = self.widgets.stored_mut(node.id) else {
                continue;
            };
            let focused = match node.kind {
                // A control with a popup has the keyboard while its popup
                // does.
                FlatKind::Control(_) => {
                    self.focus.is_focused(node.id) || self.focus.is_focused(layer_id(node.id))
                }
                // Keys its controls leave bubble up and scroll it.
                FlatKind::Container(_) => self.focus.contains_focus(node.id),
                FlatKind::Split(_) | FlatKind::Text(_) => continue,
            };
            widget.set_focused(focused);
        }
    }

    /// Closes the open traps not in `seen`, innermost first, which gives
    /// the focus back to the element that had it before each, and opens
    /// those new in `seen`, outermost first, which moves the focus in.
    pub(super) fn follow_traps(&mut self, seen: Vec<FocusId>) {
        for id in self.traps.iter().rev() {
            if !seen.contains(id) {
                self.focus.close_trap(*id);
            }
        }
        for id in &seen {
            if !self.traps.contains(id) {
                self.focus.open_trap(*id);
            }
        }
        self.traps = seen;
    }
}
