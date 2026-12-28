//! Laying a flattened tree out: how wide its texts and controls are, and the
//! layout style of each element where it is placed.

use super::super::super::app::frame::Frame;
use super::super::super::base::geometry::Rect;
use super::super::super::base::styled::{FontFamily, StyledText};
use super::super::super::base::text;
use super::super::super::base::theme::{LabelFont, Theme};
use super::super::super::render::layout::{self, Align, Edges, Length, Style};
use super::super::super::render::paragraph::Paragraph;
use super::super::super::widgets::label::{self, styled_paragraph};
use super::super::element::{Direction, Text};
use super::super::props::Sizing;
use super::{
    EDGE_SLACK, FORM_ROW_GAP, Flat, FlatKind, LABEL_GAP, Place, ROW_GAP, Room, Shape, Store,
};

// ========================================================================
// Store Implementations
// ========================================================================

impl Store {
    /// Measures in `frame` with `theme` how wide each proportional text
    /// and each control with a natural width of `flat` is, for its layout,
    /// and readies each wrapped text to be measured by it.
    pub(super) fn measure_widths<A>(
        &mut self,
        flat: &[Flat<'_, A>],
        frame: &mut Frame,
        theme: &Theme,
    ) {
        self.widths.clear();
        self.wrapped.clear();
        for (index, node) in flat.iter().enumerate() {
            if let FlatKind::Text(text) = &node.kind
                && text.wrapped
            {
                let paragraph = wrapped_paragraph(frame, theme, node, text);
                self.wrapped.insert(index, frame.wrapped_text(paragraph));
                continue;
            }
            let width = in_font(frame, node.label_font, |frame| match &node.kind {
                FlatKind::Text(text) if is_proportional(node, text) => {
                    Some(frame.paragraph_width(&styled_paragraph(&text.styled(theme.emphasis))))
                }
                FlatKind::Control(control) => control.natural_width(frame, theme),
                FlatKind::Container(shape) => shape
                    .field_labels()
                    .map(|label| label::label_width(frame, theme, label))
                    .reduce(f32::max),
                FlatKind::Split(_) | FlatKind::Text(_) => None,
            });
            if let Some(width) = width {
                self.widths.insert(index, width);
            }
        }
    }

    /// How wide the label column of the form element `index` is in
    /// `room`: its widest label, as [`Store::measure_widths`] measured it
    /// in the form's font, and the gap after it.
    pub(super) fn label_width(&self, index: usize, room: Room) -> f32 {
        let widest = self.widths.get(&index).copied().unwrap_or(0.0);
        (widest + LABEL_GAP * room.measure.label_space).ceil()
    }

    /// The layout of element `index` of `flat` and the elements inside it,
    /// laid out at `place`, in `room`. A scrolling container is a box
    /// taking the room left, unless it is laid out as the content of its
    /// own viewport.
    pub(super) fn layout_of<'t, A>(
        &'t self,
        flat: &'t [Flat<'_, A>],
        index: usize,
        place: Place,
        room: Room,
    ) -> layout::Element<'t, usize> {
        let node = &flat[index];
        let room = match node.label_font {
            Some(font) => room.in_font(font),
            None => room,
        };
        let metrics = room.metrics;
        let sizing = node.extras.as_ref().map(|extras| &extras.sizing);
        let padded = node.padding != (0.0, 0.0) || sizing.is_some_and(|s| s.padding_px.is_some());
        // A control with a natural width (a button) packs to it across a
        // row rather than taking a share, unless the app sized or grew it;
        // a padded one's box hugs it.
        let free = sizing.is_none_or(|s| s.width.is_none() && s.grow.is_none());
        let natural = match (&node.kind, place) {
            (FlatKind::Control(_), Place::Row) if free => self.widths.get(&index).copied(),
            (_, Place::Column | Place::Content | Place::Root | Place::Row) => None,
        };
        let base = match natural {
            Some(_) => Style::new(),
            None => place.style(),
        };
        // What the app set wins over what the place gives; a padded
        // element is sized by the box around it.
        let style = match padded {
            true => base,
            false => sized(base, sizing, place, room),
        };
        let element = match &node.kind {
            // A list or a table takes the room left, as a scrolling
            // container does.
            FlatKind::Control(control) if control.grows() => {
                let style = match place {
                    Place::Column if padded => base.with_height(Length::Flex(1.0)),
                    Place::Column => {
                        sized(base.with_height(Length::Flex(1.0)), sizing, place, room)
                    }
                    Place::Content | Place::Root | Place::Row => style,
                };
                layout::Element::leaf(style)
            }
            FlatKind::Control(control) => match self.widgets.control_ref(node.id, &**control) {
                Some(widget) => {
                    let style = match natural {
                        Some(width) => style.with_width(Length::Fixed(width)),
                        None => style,
                    };
                    layout::Element::measured(style, move |width| {
                        control.measure(widget, width, &room.measure)
                    })
                }
                None => layout::Element::leaf(style),
            },
            FlatKind::Text(_) if self.wrapped.contains_key(&index) => {
                layout::Element::measured(style, move |width| {
                    self.wrapped
                        .get(&index)
                        .map_or(0.0, |text| text.height(width))
                })
            }
            FlatKind::Text(text) => {
                let width = match self.widths.get(&index) {
                    // Whole pixels, so the text is never cut by a rounding.
                    Some(width) => width.ceil(),
                    None => {
                        let cells: usize = text.spans.iter().map(|(run, _)| text::width(run)).sum();
                        cells as f32 * metrics.width
                    }
                };
                // Proportional text is a line of the UI font tall, scaled with its font.
                let height = match is_proportional(node, text) {
                    true => match text.scale {
                        Some(factor) if factor.is_finite() && factor > 0.0 => {
                            (room.ui_line * factor).ceil().max(1.0)
                        }
                        _ => room.ui_line,
                    },
                    false => metrics.height,
                };
                let style = Style::new().with_height(Length::Fixed(height));
                let style = match place {
                    Place::Row => style.with_width(Length::Fixed(width)),
                    Place::Column | Place::Content | Place::Root => style,
                };
                let style = match padded {
                    true => style,
                    false => sized(style, sizing, place, room),
                };
                layout::Element::leaf(style)
            }
            // A split takes the room left, as a scrolling container does,
            // and lays its children out in its sides as it draws.
            FlatKind::Split(_) => {
                return layout::Element::leaf(rooted(base, sizing, place, room)).with_key(index);
            }
            // A lazy column takes the room left down a column, and the
            // whole height of a row beside what shares it.
            FlatKind::Container(shape)
                if shape.lazy.is_some()
                    && matches!(place, Place::Column | Place::Row)
                    && !padded =>
            {
                let style = sized(base.with_height(Length::Flex(1.0)), sizing, place, room);
                return layout::Element::leaf(style).with_key(index);
            }
            FlatKind::Container(shape) if shape.scroll && place != Place::Content => {
                return layout::Element::leaf(rooted(base, sizing, place, room)).with_key(index);
            }
            FlatKind::Container(shape) => {
                // A box whose border is drawn along its edge keeps its
                // children inside it ([`Element::inside_border`]).
                let mut edges = padding(node.padding, sizing, room);
                let inside = node
                    .extras
                    .as_ref()
                    .is_some_and(|extras| extras.surface.inside_border);
                if inside {
                    edges.top += room.border;
                    edges.right += room.border;
                    edges.bottom += room.border;
                    edges.left += room.border;
                }
                let style = sized(base, sizing, place, room).with_padding(edges);
                return self.container_layout(flat, index, shape, style, room);
            }
        };
        match padded {
            true => {
                let style = sized(base, sizing, place, room).with_padding(padding(
                    node.padding,
                    sizing,
                    room,
                ));
                let content = element.with_key(content_key(index, flat.len()));
                layout::Element::column(style, vec![content]).with_key(index)
            }
            false => element.with_key(index),
        }
    }

    /// The layout of the container `index` of `flat`, shaped as `shape`, in
    /// `style`, its gap and alignment as the app set them.
    fn container_layout<'t, A>(
        &'t self,
        flat: &'t [Flat<'_, A>],
        index: usize,
        shape: &Shape<'_>,
        style: Style,
        room: Room,
    ) -> layout::Element<'t, usize> {
        let metrics = room.metrics;
        let children = &flat[index].children;
        let sizing = flat[index].extras.as_ref().map(|extras| &extras.sizing);
        let arranged = |style: Style, across: bool| {
            let Some(sizing) = sizing else {
                return style;
            };
            let style = match sizing.gap {
                Some(gap) => style.with_gap(gap.pixels(across, room.text_unit(), room.scale)),
                None => style,
            };
            let style = match sizing.align {
                Some(align) => style.with_align(align),
                None => style,
            };
            match sizing.justify {
                Some(justify) => style.with_justify(justify),
                None => style,
            }
        };
        let element = match shape.direction {
            Direction::Column => {
                let children = children
                    .iter()
                    .map(|child| self.layout_of(flat, *child, Place::Column, room))
                    .collect();
                layout::Element::column(arranged(style, false), children)
            }
            Direction::Row => {
                let children = children
                    .iter()
                    .map(|child| self.layout_of(flat, *child, Place::Row, room))
                    .collect();
                let style = style
                    .with_gap(ROW_GAP * room.measure.label_space)
                    .with_align(Align::Center);
                layout::Element::row(arranged(style, true), children)
            }
            Direction::Form => {
                let width = self.label_width(index, room);
                let label = Style::new().with_width(Length::Fixed(width));
                let rows = children
                    .iter()
                    .map(|child| {
                        let control = self.layout_of(flat, *child, Place::Row, room);
                        let cells = vec![layout::Element::leaf(label), control];
                        layout::Element::row(Style::new(), cells).with_key(flat.len() + child)
                    })
                    .collect();
                let style = style.with_gap((FORM_ROW_GAP * metrics.height).round());
                layout::Element::column(arranged(style, false), rows)
            }
        };
        element.with_key(index)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Whether the text element `text` of `node` is set in the proportional
/// font: unless it was made monospace, or its element or an ancestor set
/// its words on the cell grid.
pub(super) fn is_proportional<A>(node: &Flat<'_, A>, text: &Text<'_>) -> bool {
    text.proportional && node.label_font != Some(LabelFont::Cells)
}

/// The wrapped `text` of `node` as the paragraph `frame` draws in `theme`,
/// in the monospace font where the element is on the cell grid.
fn wrapped_paragraph<A>(
    frame: &Frame,
    theme: &Theme,
    node: &Flat<'_, A>,
    text: &Text<'_>,
) -> Paragraph {
    let styled = text.styled(theme.emphasis);
    let styled = match is_proportional(node, text) {
        true => styled,
        false => styled
            .spans()
            .iter()
            .fold(StyledText::new(), |styled, span| {
                styled.with(span.clone().family(FontFamily::Monospace))
            }),
    };
    label::on_its_lines(frame, &styled)
}

/// `measure` run in `frame` with its words set in `font`, when given.
pub(super) fn in_font<T>(
    frame: &mut Frame,
    font: Option<LabelFont>,
    measure: impl FnOnce(&mut Frame) -> T,
) -> T {
    match font {
        Some(font) => {
            let mut out = None;
            frame.with_label_font(font, |frame| out = Some(measure(frame)));
            out.expect("measured")
        }
        None => measure(frame),
    }
}

/// How far past its right edge the scrollbar of a scroller at `rect` may
/// run: to the outer edge of the padding `room` gives, when the scroller
/// reaches that padding; else not at all.
pub(super) fn bar_outset(room: Room, rect: Rect) -> f32 {
    let right = rect.x + rect.width;
    room.bar_room
        .filter(|bar| (right - bar.inner).abs() <= EDGE_SLACK)
        .map_or(0.0, |bar| bar.outer - right)
}

/// The key of what is inside the padding of element `index`, of a tree of
/// `count` elements, among [`Rects`]: after the elements and the form rows.
pub(super) fn content_key(index: usize, count: usize) -> usize {
    2 * count + index
}

/// The blank space inside an element: `units` text units across and down,
/// and the pixels `sizing` adds, in physical pixels in `room`.
pub(super) fn padding((across, down): (f32, f32), sizing: Option<&Sizing>, room: Room) -> Edges {
    let unit = room.text_unit();
    let pixels = sizing.map_or(Edges::default(), |sizing| {
        sizing.padding(room.padding, room.scale)
    });
    Edges {
        bottom: down * unit.down + pixels.bottom,
        left: across * unit.across + pixels.left,
        right: across * unit.across + pixels.right,
        top: down * unit.down + pixels.top,
    }
}

/// `style` sized as the app set in `sizing`, for an element laid out at
/// `place` in `room`: its width and height, their bounds, and its share
/// of the room along its container's direction. A root (the window's, a
/// layer's, a split side's) has no siblings to share with and fills its
/// area already, so growing leaves it filling it.
fn sized(style: Style, sizing: Option<&Sizing>, place: Place, room: Room) -> Style {
    let Some(sizing) = sizing else {
        return style;
    };
    let (unit, scale) = (room.text_unit(), room.scale);
    let mut style = style;
    if let Some(grow) = sizing.grow {
        style = match place {
            Place::Row => style.with_width(Length::Flex(grow)),
            Place::Column | Place::Content => style.with_height(Length::Flex(grow)),
            Place::Root => style,
        };
    }
    if let Some(width) = sizing.width {
        style = style.with_width(width.length(true, unit, scale));
    }
    if let Some(height) = sizing.height {
        style = style.with_height(height.length(false, unit, scale));
    }
    if let Some(width) = sizing.min_width {
        style = style.with_min_width(width.length(true, unit, scale));
    }
    if let Some(width) = sizing.max_width {
        style = style.with_max_width(width.length(true, unit, scale));
    }
    if let Some(height) = sizing.min_height {
        style = style.with_min_height(height.length(false, unit, scale));
    }
    if let Some(height) = sizing.max_height {
        style = style.with_max_height(height.length(false, unit, scale));
    }
    if let Some(size) = sizing.min_bar {
        style = style.with_min_height(Length::Fixed(room.measure.bar_height(size)));
    }
    match sizing.shrink {
        Some(shrink) => style.with_shrink(shrink),
        None => style,
    }
}

/// Whether element `index` of `flat` registers its tab stops in a focus
/// group of their own, Tab visiting them as one block: a container or a
/// split (but a scrolling container, which the focus tree enters anyway)
/// that the app gave an order, or whose children include such a block,
/// so that order is among its siblings in the tree.
pub(super) fn is_tab_block<A>(flat: &[Flat<'_, A>], index: usize) -> bool {
    let is_block = |node: &Flat<'_, A>| match &node.kind {
        FlatKind::Container(shape) => !shape.scroll,
        FlatKind::Split(_) => true,
        FlatKind::Control(_) | FlatKind::Text(_) => false,
    };
    let node = &flat[index];
    is_block(node)
        && (node.order.is_some()
            || node.children.iter().any(|child| {
                let child = &flat[*child];
                child.order.is_some()
                    && matches!(child.kind, FlatKind::Container(_) | FlatKind::Split(_))
            }))
}

/// `style` for an element that takes the room its column leaves, as a
/// scrolling container and a split do, sized as the app set in `sizing`.
fn rooted(style: Style, sizing: Option<&Sizing>, place: Place, room: Room) -> Style {
    let style = match place {
        Place::Column => style.with_height(Length::Flex(1.0)),
        Place::Content | Place::Root | Place::Row => style,
    };
    sized(style, sizing, place, room)
}
