//! Where what is dragged may be dropped in a tree, and the light on the
//! target under the pointer.

use super::super::super::app::frame::Frame;
use super::super::super::base::geometry::{Point, Rect};
use super::super::super::base::theme::Theme;
use super::super::super::widgets::drag::{draw_drag_label, draw_drop_target};
use super::super::props::Payload;
use super::{Flat, FlatKind, Store};

// ========================================================================
// Store Implementations
// ========================================================================

impl Store {
    /// Marks the drop target of `flat` the drag under way, or the files
    /// or the image held over the window, would land on, and draws the drag's label at
    /// the pointer.
    pub(super) fn draw_drops<A>(&self, flat: &[Flat<'_, A>], frame: &mut Frame, theme: &Theme) {
        if let (Some(point), Some(payload)) = (self.drag.position(), self.drag.payload()) {
            self.draw_target(flat, point, payload, frame, theme);
            self.drag.draw(frame, &self.drag_label, theme);
        }
        if let Some(moving) = &self.control_drag {
            self.draw_target(flat, moving.position, &moving.payload, frame, theme);
            draw_drag_label(frame, moving.position, &moving.label, theme);
        }
        let files = self.file_drop.position();
        let files = files.filter(|_| self.file_drop.is_hovering());
        for (point, targets) in [
            (files, &self.file_targets),
            (self.image_drop, &self.image_targets),
        ] {
            if let Some(point) = point
                && let Some((rect, _)) = targets.iter().rev().find(|(rect, _)| rect.contains(point))
            {
                draw_drop_target(frame, *rect, true, theme);
            }
        }
    }

    /// Tells each control taking drops itself where a drag running over it
    /// would land, and the others that none is over them, before the
    /// frame draws them.
    pub(super) fn mark_control_drops<A>(&mut self, flat: &[Flat<'_, A>]) {
        let running = match (
            &self.control_drag,
            self.drag.position(),
            self.drag.payload(),
        ) {
            (Some(moving), _, _) => Some((moving.position, moving.payload.clone())),
            (None, Some(point), Some(payload)) => Some((point, payload.clone())),
            (None, _, _) => None,
        };
        let over = running.and_then(|(point, payload)| {
            let (_, index) = self.drop_target(flat, point, &payload)?;
            Some((flat[index].id, point))
        });
        for node in flat {
            let FlatKind::Control(control) = &node.kind else {
                continue;
            };
            if !control.takes_drops() {
                continue;
            }
            let Some(widget) = self.widgets.control(node.id, &**control) else {
                continue;
            };
            let point = over
                .filter(|(id, _)| *id == node.id)
                .map(|(_, point)| point);
            control.mark_drop(widget, point);
        }
    }

    /// Marks the drop target under `point` that takes `payload`: the part
    /// its marker picks ([`Element::drop_marker`]), else all of it.
    fn draw_target<A>(
        &self,
        flat: &[Flat<'_, A>],
        point: Point,
        payload: &Payload,
        frame: &mut Frame,
        theme: &Theme,
    ) {
        let Some((rect, index)) = self.drop_target(flat, point, payload) else {
            return;
        };
        // A control taking drops itself marks where they land.
        if matches!(flat[index].kind, FlatKind::Control(_)) {
            return;
        }
        let marker = flat[index]
            .extras
            .as_ref()
            .and_then(|extras| extras.drop.as_ref())
            .and_then(|target| target.marker.as_ref());
        let marked = marker.map_or(rect, |marker| {
            let local = Point::new(point.x - rect.x, point.y - rect.y);
            marker(rect, local)
        });
        draw_drop_target(frame, marked, true, theme);
    }

    /// Where the innermost drop target of `flat` under `point` that takes
    /// `payload` was drawn, outside any modal layer over it, and its
    /// index.
    pub(super) fn drop_target<A>(
        &self,
        flat: &[Flat<'_, A>],
        point: Point,
        payload: &Payload,
    ) -> Option<(Rect, usize)> {
        self.drops[self.drops_covered.min(self.drops.len())..]
            .iter()
            .rev()
            .filter(|(rect, _)| rect.contains(point))
            .find_map(|(rect, id)| {
                let index = flat.iter().position(|node| node.id == *id)?;
                let node = &flat[index];
                let takes = match (
                    node.extras.as_ref().and_then(|e| e.drop.as_ref()),
                    &node.kind,
                ) {
                    (Some(target), _) => (target.accepts)(payload.as_ref()),
                    (None, FlatKind::Control(control)) => control.takes_drop(payload.as_ref()),
                    (None, _) => false,
                };
                takes.then_some((*rect, index))
            })
    }
}
