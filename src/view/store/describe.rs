//! What the elements of a flattened tree are called and say to screen
//! readers.

use accesskit::{Node as AccessNode, Role};

use super::super::super::app::frame::Frame;
use super::super::super::base::geometry::Rect;
use super::super::element::Text;
use super::{Flat, FlatKind, TEXT_NODE};

// ========================================================================
// Functions
// ========================================================================

/// The name screen readers call the pressable region of element `index`
/// of `flat` by: the name the app gave it, its text, its tooltip, or, for
/// a container, the text inside it (a row of a list, a sidebar entry).
pub(super) fn access_name<A>(flat: &[Flat<'_, A>], index: usize) -> String {
    let node = &flat[index];
    if let Some(name) = node.extras.as_ref().and_then(|extras| extras.access_name) {
        return name.to_owned();
    }
    match &node.kind {
        FlatKind::Text(text) => text_of(text),
        FlatKind::Container(_) => {
            let mut words = Vec::new();
            let mut todo = vec![index];
            while let Some(at) = todo.pop() {
                if let FlatKind::Text(text) = &flat[at].kind {
                    words.push(text_of(text));
                }
                // Children in reading order, the first popped first.
                todo.extend(flat[at].children.iter().rev());
            }
            words.retain(|word| !word.is_empty());
            // A container with no words of its own, such as one around an
            // icon, is named by its tooltip.
            match words.is_empty() {
                true => node.tooltip.as_deref().unwrap_or_default().to_owned(),
                false => words.join(" "),
            }
        }
        FlatKind::Control(_) | FlatKind::Split(_) => {
            node.tooltip.as_deref().unwrap_or_default().to_owned()
        }
    }
}

/// Describes the text element `index` of `flat`, drawn at `rect`, to screen
/// readers, by the name the app gave it or its words, whole even where they
/// are cut; nothing where an element around it
/// is a button or an image named already, which says it.
pub(super) fn describe_text<A>(frame: &mut Frame, flat: &[Flat<'_, A>], index: usize, rect: Rect) {
    let words = access_name(flat, index);
    let is_named = |node: &Flat<'_, A>| {
        node.extras
            .as_ref()
            .is_some_and(|extras| extras.on_press.is_some() || extras.image_name.is_some())
    };
    let mut around = Some(index);
    while let Some(at) = around {
        if is_named(&flat[at]) {
            return;
        }
        around = flat[at].parent;
    }
    if words.trim().is_empty() {
        return;
    }
    // AccessKit reads a label's words from its value.
    let mut node = AccessNode::new(Role::Label);
    node.set_value(words);
    frame.access(flat[index].id.child(TEXT_NODE), rect, node);
}

/// The words element `index` of `flat` shows itself: a text's, or those of
/// the texts inside a container, in reading order; none for a control or a
/// split, whose words misty draws.
pub(super) fn own_words<A>(flat: &[Flat<'_, A>], index: usize) -> String {
    let mut words = Vec::new();
    let mut todo = vec![index];
    while let Some(at) = todo.pop() {
        match &flat[at].kind {
            FlatKind::Text(text) => words.push(text_of(text)),
            FlatKind::Container(_) => todo.extend(flat[at].children.iter().rev()),
            FlatKind::Control(_) | FlatKind::Split(_) => {}
        }
    }
    words.join(" ")
}

/// `text` with its runs of white space made single spaces and its ends
/// trimmed, for telling whether two texts say the same.
pub(super) fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What `text` says, its runs joined.
pub(super) fn text_of(text: &Text<'_>) -> String {
    text.spans.iter().map(|(run, _)| run.as_ref()).collect()
}
