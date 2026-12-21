//! [`Kept`]: the widgets the view store keeps across rebuilds, by id.
//!
//! A view rebuilt between frames can put another element at an id whose
//! widget the store still holds until the next frame's sync remakes it. So
//! every way in checks the widget's type: a control's widget is found only
//! through the control that owns it, and the store's own widgets (scroll
//! views, splits, regions) only by their type. What is not the asker's is
//! not found, and waits for the sync to replace it. No lookup can hand an
//! element another element's widget.

use std::any::Any;
use std::collections::HashMap;

use super::super::app::focus::FocusId;
use super::node::{Node, Stored};

// ========================================================================
// Data Structures
// ========================================================================

/// The widgets kept across rebuilds, each found only by an asker of its
/// type.
#[derive(Default)]
pub(crate) struct Kept {
    /// Each id's widget, and whether the sync under way saw it.
    slots: HashMap<FocusId, Slot>,
}

/// One kept widget.
struct Slot {
    /// Whether the sync under way saw its id.
    seen: bool,
    /// The widget.
    widget: Box<dyn Stored>,
}

// ========================================================================
// Kept Implementations
// ========================================================================

impl Kept {
    /// Starts a sync: every widget unseen until kept again.
    pub(crate) fn begin_sync(&mut self) {
        for slot in self.slots.values_mut() {
            slot.seen = false;
        }
    }

    /// Ends a sync: drops every widget it did not keep.
    pub(crate) fn end_sync(&mut self) {
        self.slots.retain(|_, slot| slot.seen);
    }

    /// The widget of `control` at `id`, seen by the sync: made for a new
    /// id, or made again where the id held another element's widget.
    pub(crate) fn keep_control<A>(
        &mut self,
        id: FocusId,
        control: &dyn Node<A>,
    ) -> &mut dyn Stored {
        let slot = self.slots.entry(id).or_insert_with(|| Slot {
            seen: false,
            widget: control.create(),
        });
        if !control.owns(&*slot.widget) {
            slot.widget = control.create();
        }
        slot.seen = true;
        &mut *slot.widget
    }

    /// The store's own widget of type `W` at `id`, seen by the sync: made
    /// by `make` for a new id, or where the id held a widget of another
    /// type.
    pub(crate) fn keep<W: Stored>(&mut self, id: FocusId, make: impl Fn() -> W) -> Option<&mut W> {
        let slot = self.slots.entry(id).or_insert_with(|| Slot {
            seen: false,
            widget: Box::new(make()),
        });
        if !is::<W>(&*slot.widget) {
            slot.widget = Box::new(make());
        }
        slot.seen = true;
        (&mut *slot.widget as &mut dyn Any).downcast_mut()
    }

    /// The widget of `control` at `id`; `None` while the id holds another
    /// element's.
    pub(crate) fn control<A>(
        &mut self,
        id: FocusId,
        control: &dyn Node<A>,
    ) -> Option<&mut dyn Stored> {
        let slot = self.slots.get_mut(&id)?;
        control.owns(&*slot.widget).then_some(&mut *slot.widget)
    }

    /// [`Kept::control`], to read.
    pub(crate) fn control_ref<A>(&self, id: FocusId, control: &dyn Node<A>) -> Option<&dyn Stored> {
        let slot = self.slots.get(&id)?;
        control.owns(&*slot.widget).then_some(&*slot.widget)
    }

    /// The store's own widget of type `W` at `id`; `None` while the id
    /// holds a widget of another type.
    pub(crate) fn get<W: Stored>(&mut self, id: FocusId) -> Option<&mut W> {
        let slot = self.slots.get_mut(&id)?;
        (&mut *slot.widget as &mut dyn Any).downcast_mut()
    }

    /// The widget at `id` whatever its type, for what every widget answers
    /// alike ([`Stored`]): its focus, its pointer shape.
    pub(crate) fn stored(&self, id: FocusId) -> Option<&dyn Stored> {
        self.slots.get(&id).map(|slot| &*slot.widget)
    }

    /// [`Kept::stored`], to change.
    pub(crate) fn stored_mut(&mut self, id: FocusId) -> Option<&mut dyn Stored> {
        self.slots.get_mut(&id).map(|slot| &mut *slot.widget)
    }

    /// Every widget whatever its type, for what every widget answers
    /// alike.
    pub(crate) fn all_stored(&mut self) -> impl Iterator<Item = &mut dyn Stored> {
        self.slots.values_mut().map(|slot| &mut *slot.widget)
    }

    /// How many widgets are kept, for misty's tests.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    /// Every kept widget of type `W`, for misty's tests to look inside.
    #[cfg(test)]
    pub(crate) fn all<W: Stored>(&mut self) -> impl Iterator<Item = &mut W> {
        self.slots
            .values_mut()
            .filter_map(|slot| (&mut *slot.widget as &mut dyn Any).downcast_mut())
    }

    /// Puts `other` where the first widget of type `W` is, as a view
    /// rebuilt between frames leaves another element's widget at an id,
    /// for misty's tests; whether there was one.
    #[cfg(test)]
    pub(crate) fn displace<W: Stored>(&mut self, other: impl Stored) -> bool {
        let found = self.slots.values_mut().find(|slot| is::<W>(&*slot.widget));
        match found {
            Some(slot) => {
                slot.widget = Box::new(other);
                true
            }
            None => false,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Whether `widget` is a `W`.
fn is<W: Stored>(widget: &dyn Stored) -> bool {
    (widget as &dyn Any).is::<W>()
}
