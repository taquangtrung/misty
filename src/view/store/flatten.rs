//! Flattening a tree into its elements in reading order, each with its id,
//! and the checks a debug build makes on it.

use std::collections::{HashMap, VecDeque};

use super::super::super::app::focus::FocusId;
use super::super::element::{Direction, Element, Kind, Lazy};
use super::{
    Flat, FlatKind, LAZY_FIRST_ROWS, Layer, LazyShape, LazyState, MAX_BUILT_CHILDREN, OVERLAY_SLOT,
    Pending, ROOT, Remembered, Shape, SplitShape, Tree,
};

// ========================================================================
// Functions
// ========================================================================

/// The elements of the tree `root`, in reading order, each with its id,
/// and then each layer's, a layer's own layers after it.
pub(super) fn flatten<'a, A: 'static>(
    root: Element<'a, A>,
    scope: Option<FocusId>,
    remembered: Remembered<'_>,
) -> Tree<'a, A> {
    let mut flat = Vec::new();
    let mut pending = VecDeque::new();
    let root_id = scoped(scope, ROOT);
    push_flat(
        &mut flat,
        &mut pending,
        root,
        None,
        0,
        0,
        root_id,
        None,
        scope,
        remembered,
    );
    let mut layers = Vec::new();
    while let Some(Pending {
        anchor,
        layer,
        slot,
    }) = pending.pop_front()
    {
        let root = flat.len();
        let anchor_id = flat[anchor].id;
        let id_slot = OVERLAY_SLOT + slot as u64;
        push_flat(
            &mut flat,
            &mut pending,
            layer.content,
            Some(anchor),
            slot,
            id_slot,
            anchor_id,
            None,
            scope,
            remembered,
        );
        layers.push(Layer {
            end: flat.len(),
            keys_to_app: layer.keys_to_app && layer.modal,
            modal: layer.modal,
            on_key: layer.on_key.filter(|_| layer.modal),
            on_dismiss: layer.on_dismiss.filter(|_| layer.modal),
            area: (layer.area, anchor),
            root,
        });
    }
    Tree { flat, layers }
}

/// Adds `element`, the `index`th child of the element `parent` whose id is
/// `parent_id`, its id made with `slot` unless it has its own (made under
/// `scope`), named `name` by a form label, and the elements inside it to
/// `flat`, and the layers it was given to `pending`.
#[allow(clippy::too_many_arguments)]
fn push_flat<'a, A: 'static>(
    flat: &mut Vec<Flat<'a, A>>,
    pending: &mut VecDeque<Pending<'a, A>>,
    mut element: Element<'a, A>,
    parent: Option<usize>,
    index: usize,
    slot: u64,
    parent_id: FocusId,
    name: Option<&'a str>,
    scope: Option<FocusId>,
    remembered: Remembered<'_>,
) {
    let id = match &element.id {
        Some(explicit) => scoped(scope, FocusId::new(explicit)),
        None => parent_id.child(slot),
    };
    // A panel is the container its elements are built in, around the place
    // kept for it.
    let mut slot_kept = None;
    if let Kind::Floating(panel) = element.kind {
        let slot = panel.slot();
        if let Some(kept) = remembered.panels.get(&id) {
            slot.set(kept.get());
        }
        slot_kept = Some(slot);
        element.kind = panel.build(remembered.area).kind;
    }
    let (kind, children) = match element.kind {
        Kind::Container(container) => {
            let shape = Shape {
                bars_in_padding: container.bars_in_padding,
                direction: container.direction,
                headings: container.headings,
                labels: container.labels,
                lazy: None,
                scroll: container.scroll,
            };
            (FlatKind::Container(shape), container.children)
        }
        Kind::Lazy(lazy) => lazy_rows(lazy, remembered.lazies.get(&id)),
        Kind::Floating(_) => unreachable!("a panel builds a container"),
        Kind::Control(control) => (FlatKind::Control(control), Vec::new()),
        Kind::Split(parts) => {
            let shape = SplitShape {
                axis: parts.axis,
                on_resize: parts.on_resize,
                pinned: parts.pinned,
                ratio: parts.ratio,
            };
            (FlatKind::Split(shape), parts.children)
        }
        Kind::Text(text) => (FlatKind::Text(text), Vec::new()),
    };
    let me = flat.len();
    let label_font = element
        .label_font
        .or_else(|| parent.and_then(|parent| flat[parent].label_font));
    flat.push(Flat {
        children: Vec::new(),
        context: element.context,
        explicit: element.id,
        extras: element.extras,
        id,
        index,
        kind,
        label_font,
        name,
        order: element.order,
        padding: element.padding,
        parent,
        slot: slot_kept,
        tooltip: element.tooltip,
    });
    for (slot, layer) in element.overlays.into_iter().enumerate() {
        if let Some(layer) = layer {
            pending.push_back(Pending {
                anchor: me,
                layer,
                slot,
            });
        }
    }
    for (place, child) in children.into_iter().enumerate() {
        let label = match &flat[me].kind {
            FlatKind::Container(shape) => shape.labels.get(place).copied(),
            FlatKind::Control(_) | FlatKind::Split(_) | FlatKind::Text(_) => None,
        };
        let name = label.filter(|label| !label.is_empty());
        // A lazy column's row keeps its id by which row it is, whichever
        // rows are built around it.
        let slot = match &flat[me].kind {
            FlatKind::Container(Shape {
                lazy: Some(lazy), ..
            }) => lazy.first + place,
            FlatKind::Container(_)
            | FlatKind::Control(_)
            | FlatKind::Split(_)
            | FlatKind::Text(_) => place,
        };
        let child_index = flat.len();
        push_flat(
            flat,
            pending,
            child,
            Some(me),
            place,
            slot as u64,
            id,
            name,
            scope,
            remembered,
        );
        flat[me].children.push(child_index);
    }
}

/// The flattened shape of the lazy column `lazy` and the rows it builds:
/// those `state` says show, or its first rows before it was ever drawn.
fn lazy_rows<'a, A>(
    lazy: Lazy<'a, A>,
    state: Option<&LazyState>,
) -> (FlatKind<'a, A>, Vec<Element<'a, A>>) {
    let count = lazy.rows.count();
    let rows = match state {
        Some(state) if !state.rows.is_empty() || count == 0 => {
            state.rows.start.min(count)..state.rows.end.min(count)
        }
        _ => 0..count.min(LAZY_FIRST_ROWS),
    };
    let shape = Shape {
        bars_in_padding: false,
        direction: Direction::Column,
        headings: Vec::new(),
        labels: Vec::new(),
        lazy: Some(LazyShape {
            count,
            cursor: lazy.cursor,
            first: rows.start,
        }),
        scroll: true,
    };
    let children = rows.map(|row| lazy.rows.row(row)).collect();
    (FlatKind::Container(shape), children)
}

/// `id` as a tree under `scope` has it: `id` itself in a window's own
/// tree, and a child of `scope` in a tree sharing its window.
pub(super) fn scoped(scope: Option<FocusId>, id: FocusId) -> FocusId {
    match scope {
        Some(scope) => scope.child(id.get()),
        None => id,
    }
}

/// Panics when two elements of `flat` have one id, naming both.
pub(super) fn check_unique_ids<A>(flat: &[Flat<'_, A>]) {
    let mut seen: HashMap<FocusId, usize> = HashMap::with_capacity(flat.len());
    for (index, node) in flat.iter().enumerate() {
        if let Some(first) = seen.insert(node.id, index) {
            let name = node
                .explicit
                .as_deref()
                .map_or_else(|| path(flat, index), str::to_owned);
            panic!(
                "misty: two elements have the id {name:?} ({} and {}).\nGive one of them \
                 another id with `.id(..)`, or build it once.",
                path(flat, first),
                path(flat, index),
            );
        }
    }
}

/// Panic, in a debug build, on a container holding more elements than
/// [`MAX_BUILT_CHILDREN`]: a list that grows with the app's data, built
/// whole, which slows every frame with each row it gains.
pub(super) fn check_no_long_lists<A>(flat: &[Flat<'_, A>]) {
    for (index, node) in flat.iter().enumerate() {
        let count = node.children.len();
        if matches!(node.kind, FlatKind::Container(_)) && count > MAX_BUILT_CHILDREN {
            panic!(
                "misty: the {} at {} holds {count} elements, every one built and laid out \
                 each frame.\nList them in a `lazy_column` over a `LazySource`, in a \
                 `Page::filled` page, which builds only the rows that show.",
                kind_name(&node.kind),
                path(flat, index),
            );
        }
    }
}

/// The first control keeping state inside the container `index` of `flat`
/// whose id is its place, through containers that have no id of their own
/// either.
pub(super) fn implicit_control<A>(flat: &[Flat<'_, A>], index: usize) -> Option<usize> {
    flat[index]
        .children
        .iter()
        .filter(|child| flat[**child].explicit.is_none())
        .find_map(|child| match &flat[*child].kind {
            FlatKind::Control(control) if control.keeps_state() => Some(*child),
            FlatKind::Control(_) | FlatKind::Text(_) => None,
            FlatKind::Container(_) | FlatKind::Split(_) => implicit_control(flat, *child),
        })
}

/// Where element `index` of `flat` is in the tree, as messages name it:
/// each element's kind from the root down, with its place among its
/// siblings (`column/0/form/3/slider`).
pub(super) fn path<A>(flat: &[Flat<'_, A>], index: usize) -> String {
    let mut chain = vec![index];
    while let Some(parent) = flat[*chain.last().unwrap_or(&index)].parent {
        chain.push(parent);
    }
    chain
        .iter()
        .rev()
        .enumerate()
        .map(|(depth, at)| match depth {
            0 => kind_name(&flat[*at].kind).to_owned(),
            _ => format!("{}/{}", flat[*at].index, kind_name(&flat[*at].kind)),
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// What messages call an element of `kind`.
pub(super) fn kind_name<A>(kind: &FlatKind<'_, A>) -> &'static str {
    match kind {
        FlatKind::Container(shape) => match shape.direction {
            Direction::Column => "column",
            Direction::Form => "form",
            Direction::Row => "row",
        },
        FlatKind::Control(control) => control.kind(),
        FlatKind::Split(_) => "split",
        FlatKind::Text(_) => "text",
    }
}
