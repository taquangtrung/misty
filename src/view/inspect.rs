//! The element inspector: marks the element under the pointer, or the one
//! with the keyboard while the pointer is elsewhere, and tells on a card
//! what it is, where it is, and what screen readers hear of it. For the
//! person building the app; it takes no input, so the app stays usable
//! under it.

use accesskit::Role;

use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::geometry::{Point, Rect};
use super::super::base::styled::{FontFamily, Span, StyledText, TextSize};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::render::icon::logical;
use super::super::widgets::detail_card::DetailCard;
use super::super::widgets::drag::draw_drop_target;

// ========================================================================
// Constants
// ========================================================================

/// How much larger than the card's words the element's kind is.
const TITLE_SCALE: f32 = 1.5;

/// The space kept between the pointer and the card, in logical pixels.
const POINTER_GAP: f32 = 16.0;

// ========================================================================
// Data Structures
// ========================================================================

/// Whether a window's inspector shows, and the elements the last frame drew
/// for it to choose from.
#[derive(Debug, Default)]
pub(crate) struct Inspector {
    /// Whether it shows.
    on: bool,
    /// The elements drawn, in the order drawn, the topmost last; none while
    /// it is off.
    parts: Vec<Part>,
}

/// An element drawn while the inspector shows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Part {
    /// Its id.
    pub(crate) id: FocusId,
    /// Its index in the flattened tree.
    pub(crate) index: usize,
    /// Where it was laid out.
    pub(crate) rect: Rect,
    /// The part of it in sight.
    pub(crate) shown: Rect,
}

/// What the card tells of one element.
#[derive(Debug)]
pub(crate) struct Inspected {
    /// Its role and name as screen readers have them, if it is described.
    pub(crate) access: Option<(Role, Option<String>)>,
    /// How it stands with the keyboard.
    pub(crate) focus: FocusStanding,
    /// What it is.
    pub(crate) kind: &'static str,
    /// The id the app gave it, if it gave one.
    pub(crate) name: Option<String>,
    /// Where it is in the tree.
    pub(crate) path: String,
}

/// How an element stands with the keyboard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FocusStanding {
    /// It can take the keyboard.
    Focusable,
    /// It has the keyboard.
    Focused,
    /// It never takes the keyboard.
    None,
}

// ========================================================================
// Inspector Implementations
// ========================================================================

impl Inspector {
    /// Shows the inspector, or puts it away.
    pub(crate) fn toggle(&mut self) {
        self.on = !self.on;
        self.parts.clear();
    }

    /// Whether it shows.
    pub(crate) fn is_on(&self) -> bool {
        self.on
    }

    /// Forgets the elements drawn so far: a new frame starts, or a modal
    /// layer covers them.
    pub(crate) fn clear(&mut self) {
        self.parts.clear();
    }

    /// Takes in an element drawn over the ones before it.
    pub(crate) fn note(&mut self, part: Part) {
        self.parts.push(part);
    }

    /// The element to tell about: the topmost under `pointer`, or the one
    /// `is_focused` says has the keyboard while the pointer is over none.
    pub(crate) fn target(
        &self,
        pointer: Option<Point>,
        is_focused: impl Fn(FocusId) -> bool,
    ) -> Option<Part> {
        let topmost = self.parts.iter().rev();
        pointer
            .and_then(|pointer| topmost.clone().find(|part| part.shown.contains(pointer)))
            .or_else(|| topmost.clone().find(|part| is_focused(part.id)))
            .copied()
    }
}

// ========================================================================
// Free Functions
// ========================================================================

/// Marks `part` over everything in `frame` and tells what `inspected` says
/// of it on a card by `pointer`, or by the element without one, inside
/// `bounds`, described to screen readers as `id`.
pub(crate) fn draw_inspected(
    frame: &mut Frame,
    theme: &Theme,
    (part, inspected): (&Part, &Inspected),
    pointer: Option<Point>,
    bounds: Rect,
    id: FocusId,
) {
    draw_drop_target(frame, part.shown, false, theme);
    let gap = logical(POINTER_GAP, frame.scale_factor());
    let anchor = pointer
        .filter(|pointer| part.shown.contains(*pointer))
        .map_or(part.shown, |pointer| {
            Rect::new(pointer.x + gap, pointer.y - gap, 0.0, 2.0 * gap)
        });
    let mut card = card_of(part, inspected, anchor, frame.scale_factor(), theme);
    card.draw(frame, bounds, theme);
    card.access(frame, id);
}

/// The card by `anchor` telling what `inspected` says of `part`, its place
/// and size in logical pixels, as an app's sizes are.
fn card_of(
    part: &Part,
    inspected: &Inspected,
    anchor: Rect,
    scale_factor: f64,
    theme: &Theme,
) -> DetailCard {
    let strings = &theme.strings;
    let words = |text: String| Span::new(text, ThemeToken::Foreground.into());
    let muted = |text: String| Span::new(text, ThemeToken::Muted.into());
    let or_none = |text: Option<String>| match text {
        Some(text) => words(text),
        None => muted(strings.inspector_none.to_string()),
    };
    let px = |pixels: f32| (f64::from(pixels) / scale_factor).round();
    let kind = words(inspected.kind.to_owned())
        .emphasized(theme.emphasis)
        .size(TextSize::Scale(TITLE_SCALE));
    let title = match &inspected.name {
        Some(name) => {
            StyledText::from(kind).with(muted(format!("  {name}")).family(FontFamily::Monospace))
        }
        None => kind.into(),
    };
    let rect = part.rect;
    let (role, name) = match &inspected.access {
        Some((role, name)) => (Some(format!("{role:?}")), name.clone()),
        None => (None, None),
    };
    let focus = match inspected.focus {
        FocusStanding::Focusable => Some(strings.inspector_focusable.to_string()),
        FocusStanding::Focused => Some(strings.inspector_focused.to_string()),
        FocusStanding::None => None,
    };
    DetailCard::new(strings.inspector.as_ref(), anchor)
        .with_line(title)
        .with_line(muted(inspected.path.clone()).family(FontFamily::Monospace))
        .with_divider()
        .with_heading(strings.inspector_layout.as_ref())
        .with_field(
            strings.inspector_position.as_ref(),
            words(format!("{}, {}", px(rect.x), px(rect.y))),
        )
        .with_field(
            strings.inspector_size.as_ref(),
            words(format!("{} \u{d7} {}", px(rect.width), px(rect.height))),
        )
        .with_heading(strings.inspector_accessibility.as_ref())
        .with_field(strings.inspector_role.as_ref(), or_none(role))
        .with_field(strings.inspector_name.as_ref(), or_none(name))
        .with_field(strings.inspector_focus.as_ref(), or_none(focus))
}
