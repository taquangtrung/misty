//! Drawing a flattened tree in order, each element where it was laid out,
//! and noting what takes the pointer there.

use super::super::super::app::focus::FocusId;
use super::super::super::app::frame::Frame;
use super::super::super::app::mirror::Flip;
use super::super::super::app::widget::Widget;
use super::super::super::base::box_style::{Border, BoxStyle};
use super::super::super::base::clock;
use super::super::super::base::geometry::{Point, Rect};
use super::super::super::base::look::{Interaction, Look, Role as ControlRole};
use super::super::super::base::theme::Theme;
use super::super::super::widgets::label::{self, draw_proportional_label, styled_paragraph};
use super::super::super::widgets::popup_frame::draw_header_band;
use super::super::node::layer_id;
use super::super::props::{Corners, ElementSize, Extent, Extras};
use super::super::region::{RegionBox, describe_button, describe_image, region_id};
use super::describe::{access_name, describe_text, own_words, squeezed, text_of};
use super::flatten::path;
use super::sizing::{bar_outset, is_proportional, is_tab_block, padding};
use super::{
    BarRoom, CUT_SLACK, Flat, FlatKind, GROUP_NODE, LAZY_FIRST_ROW_UNITS, LazyShape, Place, Rects,
    Room, ScrollContext, Shape, Shaped, Store,
};

// ========================================================================
// Store Implementations
// ========================================================================

impl Store {
    /// Draws element `index` of `flat` and the elements inside it, at
    /// `rects`, into `frame`: registering each control in the focus tree
    /// and describing it, and noting in `reveal` where the focused control
    /// lies inside the scrolling container `scroll` it is drawn in. A
    /// container that orders its tab stops as one block
    /// ([`is_tab_block`]) registers them inside a focus group.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint<A>(
        &mut self,
        flat: &[Flat<'_, A>],
        index: usize,
        rects: &mut Rects,
        frame: &mut Frame,
        theme: &Theme,
        room: Room,
        scroll: Option<ScrollContext>,
        reveal: &mut Option<(FocusId, Rect)>,
    ) {
        let node = &flat[index];
        if let Some(font) = node.label_font
            && frame.label_font(theme) != font
        {
            frame.with_label_font(font, |frame| {
                self.paint(flat, index, rects, frame, theme, room, scroll, reveal);
            });
            return;
        }
        if !is_tab_block(flat, index) {
            self.paint_element(flat, index, rects, frame, theme, room, scroll, reveal);
            return;
        }
        let group = node.id.child(GROUP_NODE);
        self.focus.enter_group(group, rects.get(index));
        if let Some(order) = node.order {
            self.focus.set_order(group, order);
        }
        self.paint_element(flat, index, rects, frame, theme, room, scroll, reveal);
        self.focus.leave();
    }

    /// Draws element `index` of `flat` and the elements inside it, as
    /// [`Store::paint`] says, inside the focus group it may have opened.
    #[allow(clippy::too_many_arguments)]
    fn paint_element<A>(
        &mut self,
        flat: &[Flat<'_, A>],
        index: usize,
        rects: &mut Rects,
        frame: &mut Frame,
        theme: &Theme,
        room: Room,
        scroll: Option<ScrollContext>,
        reveal: &mut Option<(FocusId, Rect)>,
    ) {
        let node = &flat[index];
        let rect = rects.get(index);
        if node.explicit.is_some()
            && let Some(scroll) = scroll
        {
            let at = Rect::new(
                rect.x - scroll.origin.x,
                rect.y - scroll.origin.y,
                rect.width,
                rect.height,
            );
            self.named.insert(node.id, (scroll.id, at));
        }
        self.paint_extras(flat, index, rect, frame, theme, scroll);
        // What it shows is inside its padding; its box, and what the
        // pointer finds, is all of it.
        let content = rects.content(index, flat.len());
        if !matches!(node.kind, FlatKind::Control(_)) {
            self.note_inspected(flat, index, rect, scroll);
        }
        // An element that scrolls itself fills the height its parent
        // leaves, which a scrolling container leaves unbounded.
        let scrolls = match &node.kind {
            FlatKind::Control(control) => control.scrolls_itself(),
            FlatKind::Container(shape) => shape.lazy.is_some(),
            FlatKind::Split(_) | FlatKind::Text(_) => false,
        };
        if scroll.is_some() && scrolls {
            frame.note_nested_scroll(|| path(flat, index));
        }
        match &node.kind {
            FlatKind::Text(_) if self.wrapped.contains_key(&index) => {
                if let Some(text) = self.wrapped.get(&index) {
                    frame.draw_paragraph(&text.paragraph, content, theme);
                }
                describe_text(frame, flat, index, rect);
                self.note_regions(flat, index, rect, scroll);
            }
            FlatKind::Text(text) => {
                let origin = Point::new(content.x, content.y);
                let styled = text.styled(theme.emphasis);
                let needed = match is_proportional(node, text) {
                    true => {
                        draw_proportional_label(frame, theme, &styled, origin, content);
                        frame.paragraph_width(&styled_paragraph(&styled))
                    }
                    false => {
                        // Layout rounds the box to whole pixels, which can
                        // leave it a hair short of the cells it was measured
                        // for; the slack keeps a whole character from
                        // vanishing for it.
                        let room = Rect {
                            width: content.width + CUT_SLACK,
                            ..content
                        };
                        frame.draw_text(&styled, origin, room, theme);
                        styled.width() as f32 * frame.cell_metrics().width
                    }
                };
                describe_text(frame, flat, index, rect);
                self.note_regions(flat, index, rect, scroll);
                // Text cut short says it whole under the pointer, unless
                // what holds it has a tooltip of its own.
                if needed > content.width + CUT_SLACK && !has_tooltip_above(flat, index) {
                    self.note_tip(rect, scroll, text_of(text));
                }
            }
            FlatKind::Control(control) => {
                let Some(widget) = self.widgets.control(node.id, &**control) else {
                    return;
                };
                let drawn = control.draw(widget, frame, content, theme);
                // The items on screen, for an app that goes by them, as a
                // lazy column's rows are reported.
                let asks = node
                    .extras
                    .as_ref()
                    .is_some_and(|extras| extras.on_rows_shown.is_some());
                if asks && let Some(shown) = control.shown(&*widget) {
                    self.rows_shown.insert(node.id, shown);
                }
                let hit = drawn.hit;
                self.shapes.push(Shaped {
                    id: node.id,
                    rect: hit,
                    through: control.shape_through(),
                });
                if control.takes_drops() {
                    self.drops.push((hit, node.id));
                }
                if let Some(layer) = drawn.layer {
                    self.popups.push((layer_id(node.id), layer));
                }
                if let Some(over) = drawn.over {
                    self.overs.push((node.id, over));
                }
                if control.is_focusable() {
                    match control.draws_focus_ring() {
                        true => self.focus.register(node.id, hit),
                        false => self.focus.register_without_ring(node.id, hit),
                    }
                    self.hits.push((node.id, hit));
                    if let Some(order) = node.order {
                        self.focus.set_order(node.id, order);
                    }
                } else if control.takes_pointer() {
                    self.focus.register_hit(node.id, hit);
                }
                control.describe(&*widget, frame, node.id);
                for (rect, help) in control.tips(&*widget) {
                    let shown = match scroll {
                        Some(scroll) => rect.intersection(&scroll.viewport),
                        None => Some(rect),
                    };
                    if let Some(rect) = shown {
                        self.tips.push((rect, help));
                    }
                }
                if self.focus.is_focused(node.id) {
                    self.caret = control.caret(&*widget);
                    *reveal = scroll.map(|scroll| {
                        let at = Rect::new(
                            hit.x - scroll.origin.x,
                            hit.y - scroll.origin.y,
                            hit.width,
                            hit.height,
                        );
                        (scroll.id, at)
                    });
                }
                self.note_regions(flat, index, hit, scroll);
                self.note_inspected(flat, index, hit, scroll);
            }
            FlatKind::Split(shape) => {
                self.note_regions(flat, index, rect, scroll);
                let Some(split) = self.split_box(node.id) else {
                    return;
                };
                let sides = split.draw(frame, rect, theme);
                for (child, side) in node.children.iter().zip(sides) {
                    {
                        let layout = self.layout_of(flat, *child, Place::Root, room);
                        rects.take(&layout.compute(side), flat.len(), Some(index));
                    }
                    self.paint(flat, *child, rects, frame, theme, room, scroll, reveal);
                }
                // Over its sides, for the divider's grab either side of it;
                // a press in a side falls through to the elements there.
                if !shape.pinned {
                    self.focus.register_hit(node.id, rect);
                    self.shapes.push(Shaped {
                        id: node.id,
                        rect,
                        through: true,
                    });
                }
            }
            FlatKind::Container(Shape {
                lazy: Some(lazy), ..
            }) => {
                self.note_regions(flat, index, rect, scroll);
                self.paint_lazy(flat, index, *lazy, rects, frame, theme, room, reveal);
            }
            FlatKind::Container(shape) if shape.scroll => {
                self.note_regions(flat, index, rect, scroll);
                self.paint_scrolled(flat, index, rects, frame, theme, room, reveal);
            }
            FlatKind::Container(shape) => {
                self.note_regions(flat, index, rect, scroll);
                let width = self.label_width(index, room);
                let room = match shape.bars_in_padding {
                    true => {
                        let sizing = node.extras.as_ref().map(|extras| &extras.sizing);
                        let outer = rect.x + rect.width;
                        let inner = outer - padding(node.padding, sizing, room).right;
                        Room {
                            bar_room: Some(BarRoom { inner, outer }),
                            ..room
                        }
                    }
                    false => room,
                };
                let mut children = |frame: &mut Frame| {
                    for (place, child) in node.children.iter().enumerate() {
                        if let Some(label) = shape.labels.get(place) {
                            let row = rects.get(flat.len() + child);
                            match shape.headings.get(place).copied().unwrap_or(false) {
                                true => draw_heading(frame, label, row, theme),
                                false => draw_label(frame, label, row, width, theme),
                            }
                        }
                        self.paint(flat, *child, rects, frame, theme, room, scroll, reveal);
                    }
                };
                // Inside a box's border its children keep to the border's
                // curve too, so none squares off a corner.
                let surface = node.extras.as_ref().map(|extras| extras.surface);
                match surface.filter(|surface| surface.inside_border) {
                    Some(surface) => {
                        let border = room.border;
                        let inside = Rect::new(
                            rect.x + border,
                            rect.y + border,
                            (rect.width - 2.0 * border).max(0.0),
                            (rect.height - 2.0 * border).max(0.0),
                        );
                        let outer = corner_radius(surface.corners, theme, frame.scale_factor());
                        let radius = (outer - border).max(0.0);
                        frame.clipped_rounded(inside, radius, children);
                    }
                    None => children(frame),
                }
            }
        }
    }

    /// Draws the scrolling container `index` of `flat` at `rects`, then its
    /// children laid out inside its viewport, shifted by its offset and cut
    /// to it, as [`Store::paint`] draws them.
    #[allow(clippy::too_many_arguments)]
    fn paint_scrolled<A>(
        &mut self,
        flat: &[Flat<'_, A>],
        index: usize,
        rects: &mut Rects,
        frame: &mut Frame,
        theme: &Theme,
        room: Room,
        reveal: &mut Option<(FocusId, Rect)>,
    ) {
        let node = &flat[index];
        let rect = rects.get(index);
        let height = {
            let content = self.layout_of(flat, index, Place::Content, room);
            content
                .compute(rect)
                .rect(&index)
                .map_or(0.0, |rect| rect.height)
        };
        let Some(scroll) = self.scroll_view(node.id) else {
            return;
        };
        scroll.set_content_size(0.0, height);
        scroll.set_outset(bar_outset(room, rect));
        let viewport = scroll.draw(frame, rect, theme);
        let pointer_area = scroll.pointer_area().unwrap_or(viewport);
        scroll.access(frame, node.id);
        let offset = scroll.offset();
        let origin = Point::new(viewport.x, viewport.y - offset.y);
        {
            let content = self.layout_of(flat, index, Place::Content, room);
            let area = Rect::new(origin.x, origin.y, viewport.width, viewport.height);
            rects.take(&content.compute(area), flat.len(), Some(index));
        }
        // Its controls register inside it, so they show only within it.
        self.focus.enter(node.id, pointer_area);
        if let Some(order) = node.order {
            self.focus.set_order(node.id, order);
        }
        let context = ScrollContext {
            id: node.id,
            origin,
            viewport,
        };
        let width = match &node.kind {
            FlatKind::Container(_) => self.label_width(index, room),
            FlatKind::Control(_) | FlatKind::Split(_) | FlatKind::Text(_) => 0.0,
        };
        // What it holds scrolls inside it, so no bar there runs past it.
        let inner = Room {
            bar_room: None,
            ..room
        };
        frame.clipped(viewport, |frame| {
            let FlatKind::Container(shape) = &node.kind else {
                return;
            };
            for (place, child) in node.children.iter().enumerate() {
                if let Some(label) = shape.labels.get(place) {
                    let row = rects.get(flat.len() + child);
                    match shape.headings.get(place).copied().unwrap_or(false) {
                        true => draw_heading(frame, label, row, theme),
                        false => draw_label(frame, label, row, width, theme),
                    }
                }
                self.paint(
                    flat,
                    *child,
                    rects,
                    frame,
                    theme,
                    inner,
                    Some(context),
                    reveal,
                );
            }
        });
        self.focus.leave();
    }

    /// Draws the lazy column `index` of `flat`, holding the rows `lazy` says
    /// of all it has, at `rects`: scrolled as its view says, the cursor's row
    /// brought into view when it moved, its rows laid out from where the
    /// first sits in all of them and clipped to it. Notes how tall the rows
    /// were and which to build next, and asks for another frame when they
    /// are not the ones built.
    #[allow(clippy::too_many_arguments)]
    fn paint_lazy<A>(
        &mut self,
        flat: &[Flat<'_, A>],
        index: usize,
        lazy: LazyShape,
        rects: &mut Rects,
        frame: &mut Frame,
        theme: &Theme,
        room: Room,
        reveal: &mut Option<(FocusId, Rect)>,
    ) {
        let node = &flat[index];
        let rect = rects.get(index);
        let state = self.lazies.entry(node.id).or_default();
        let average = match state.average > 0.0 {
            true => state.average,
            false => (LAZY_FIRST_ROW_UNITS * room.measure.label_line).round(),
        };
        let moved = state.cursor != Some(lazy.cursor);
        state.cursor = Some(lazy.cursor);
        let Some(scroll) = self.scroll_view(node.id) else {
            return;
        };
        scroll.set_content_size(0.0, lazy.count as f32 * average);
        scroll.set_outset(bar_outset(room, rect));
        let viewport = scroll.draw(frame, rect, theme);
        let pointer_area = scroll.pointer_area().unwrap_or(viewport);
        scroll.access(frame, node.id);
        // The cursor's row comes into view at once when it moved: a jump
        // need not build every row it passes.
        if moved && lazy.count > 0 {
            let top = lazy.cursor as f32 * average;
            let offset = scroll.offset().y;
            let to = if top < offset {
                Some(top)
            } else if top + average > offset + viewport.height {
                Some(top + average - viewport.height)
            } else {
                None
            };
            if let Some(to) = to {
                scroll.scroll_to(Point::new(0.0, to));
            }
        }
        let offset = scroll.offset();
        let origin = Point::new(viewport.x, viewport.y - offset.y);
        // The rows built sit where the first is among all of them.
        let top = origin.y + lazy.first as f32 * average;
        {
            let content = self.layout_of(flat, index, Place::Content, room);
            let area = Rect::new(origin.x, top, viewport.width, viewport.height);
            rects.take(&content.compute(area), flat.len(), Some(index));
        }
        self.focus.enter(node.id, pointer_area);
        if let Some(order) = node.order {
            self.focus.set_order(node.id, order);
        }
        let context = ScrollContext {
            id: node.id,
            origin,
            viewport,
        };
        // What it holds scrolls inside it, so no bar there runs past it.
        let inner = Room {
            bar_room: None,
            ..room
        };
        frame.clipped(viewport, |frame| {
            for child in &node.children {
                self.paint(
                    flat,
                    *child,
                    rects,
                    frame,
                    theme,
                    inner,
                    Some(context),
                    reveal,
                );
            }
        });
        self.focus.leave();
        // How tall the rows were, and which show now with a view's worth
        // more above and below, for a wheel's glide to find built.
        let heights: Vec<f32> = node
            .children
            .iter()
            .map(|child| rects.get(*child).height)
            .collect();
        let state = self.lazies.entry(node.id).or_default();
        if !heights.is_empty() {
            state.average = heights.iter().sum::<f32>() / heights.len() as f32;
        }
        let average = state.average.max(1.0);
        let above = (offset.y - viewport.height).max(0.0);
        let below = offset.y + 2.0 * viewport.height;
        let first = ((above / average).floor() as usize).min(lazy.count);
        let end = ((below / average).ceil() as usize).min(lazy.count);
        let built = lazy.first..lazy.first + node.children.len();
        // Another frame, where what shows is not all built.
        let wanted = ((offset.y / average).floor() as usize).min(lazy.count)
            ..(((offset.y + viewport.height) / average).ceil() as usize).min(lazy.count);
        if wanted.start < built.start || wanted.end > built.end {
            self.lazy_again = true;
        }
        state.rows = first..end;
        // The rows on screen, as laid out, for an app that goes by them.
        if node
            .extras
            .as_ref()
            .is_some_and(|extras| extras.on_rows_shown.is_some())
        {
            let bottom = viewport.y + viewport.height;
            let mut on_screen = node.children.iter().enumerate().filter(|(_, child)| {
                let row = rects.get(**child);
                row.y + row.height > viewport.y && row.y < bottom
            });
            let shown = match (on_screen.next(), on_screen.next_back()) {
                (Some((top, _)), Some((last, _))) => lazy.first + top..lazy.first + last + 1,
                (Some((top, _)), None) => lazy.first + top..lazy.first + top + 1,
                (None, _) => lazy.first..lazy.first,
            };
            self.rows_shown.insert(node.id, shown);
        }
    }

    /// Draws the surface `node` was given under it at `rect`, inside the
    /// scrolling container `scroll` (if any), and registers its region for
    /// the pointer (a tab stop, described as a button, when it takes
    /// presses and is not a control already), noting where it takes drops.
    fn paint_extras<A>(
        &mut self,
        flat: &[Flat<'_, A>],
        index: usize,
        rect: Rect,
        frame: &mut Frame,
        theme: &Theme,
        scroll: Option<ScrollContext>,
    ) {
        let node = &flat[index];
        let Some(extras) = &node.extras else {
            return;
        };
        if let Some(key) = extras.app_region {
            self.app_regions.push((key, rect));
        }
        if extras.keep_in_view
            && let Some(scroll) = scroll
        {
            let at = Rect::new(
                rect.x - scroll.origin.x,
                rect.y - scroll.origin.y,
                rect.width,
                rect.height,
            );
            self.kept = Some((node.id, scroll.id, at));
        }
        if extras.on_size_change.is_some() {
            let size = ElementSize {
                height: rect.height,
                scale_factor: frame.scale_factor(),
                width: rect.width,
            };
            self.laid_out.insert(node.id, size);
        }
        let region = region_id(node.id);
        if let Some(kept) = self.widgets.get::<RegionBox>(region) {
            let flip = match &node.kind {
                FlatKind::Control(control) if control.is_left_to_right() => {
                    Flip::unturned(frame, rect)
                }
                FlatKind::Container(_)
                | FlatKind::Control(_)
                | FlatKind::Split(_)
                | FlatKind::Text(_) => Flip::default(),
            };
            kept.place(rect, flip, extras);
        }
        if extras.lights_on_hover() {
            self.lights.push((rect, region));
        }
        let state = Interaction {
            disabled: false,
            holds_hover: self.holding.contains(&region),
            hover: self.light.level(&region, clock::now()),
            pressed: self.pressed == Some(region),
            selected: extras.surface.selected,
        };
        draw_surface(frame, rect, extras, state, theme);
        if !extras.has_region() {
            return;
        }
        self.shapes.push(Shaped::new(rect, region));
        let is_control = matches!(&node.kind, FlatKind::Control(control) if control.is_focusable());
        if (extras.on_press.is_some() || extras.on_pointer_press.is_some()) && !is_control {
            frame.note_pressable(rect, || access_name(flat, index), !extras.surface.unlit);
        }
        match extras.on_press.is_some() && !is_control {
            true => {
                self.focus.register(region, rect);
                self.hits.push((region, rect));
                // A container's order is its group's or its scrolling
                // view's.
                if let Some(order) = node.order
                    && !matches!(node.kind, FlatKind::Container(_) | FlatKind::Split(_))
                {
                    self.focus.set_order(region, order);
                }
                describe_button(frame, region, rect, &access_name(flat, index));
            }
            false => self.focus.register_hit(region, rect),
        }
        if let Some(name) = extras.image_name {
            describe_image(frame, region, rect, name);
        }
        let shown = match scroll {
            Some(scroll) => rect.intersection(&scroll.viewport),
            None => Some(rect),
        };
        let Some(shown) = shown else {
            return;
        };
        if extras.drop.is_some() {
            self.drops.push((shown, node.id));
        }
        if extras.file_drop.is_some() {
            self.file_targets.push((shown, node.id));
        }
        if extras.image_drop.is_some() {
            self.image_targets.push((shown, node.id));
        }
    }

    /// Notes where element `index` of `flat` was drawn, at `rect` inside
    /// the scrolling container `scroll` (if any), when it has a tooltip or
    /// a context menu callback, for the pointer to find.
    fn note_regions<A>(
        &mut self,
        flat: &[Flat<'_, A>],
        index: usize,
        rect: Rect,
        scroll: Option<ScrollContext>,
    ) {
        let node = &flat[index];
        // A tooltip saying only what its element shows says nothing.
        if let Some(help) = &node.tooltip
            && squeezed(help) != squeezed(&own_words(flat, index))
        {
            self.note_tip(rect, scroll, help.to_string());
        }
        if node.context.is_some()
            && let Some(rect) = shown_part(rect, scroll)
        {
            self.contexts.push((rect, node.id));
        }
    }

    /// Notes `help` as the tooltip of what was drawn at `rect` inside the
    /// scrolling container `scroll` (if any), for the pointer to find.
    fn note_tip(&mut self, rect: Rect, scroll: Option<ScrollContext>, help: String) {
        if let Some(rect) = shown_part(rect, scroll) {
            self.tips.push((rect, help));
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Whether `node` draws a box (a background or a border) a press inside
/// lands on, as a card's does.
pub(super) fn is_boxed<A>(node: &Flat<'_, A>) -> bool {
    node.extras.as_ref().is_some_and(|extras| {
        extras.surface.background.is_some()
            || extras.surface.border.is_some()
            || extras.surface.header.is_some()
    })
}

/// How round `corners` are in `theme`, in physical pixels at `scale`.
fn corner_radius(corners: Corners, theme: &Theme, scale: f64) -> f32 {
    let radius = match corners {
        Corners::Box => theme.shape.corner_radius,
        Corners::Control => theme.shape.control_radius,
        Corners::Square => 0,
    };
    f32::from(radius) * scale as f32
}

/// Draws a form's `label`, muted, at the left of its `row`, `width` wide,
/// centered on the row's height, in the frame's label font.
fn draw_label(frame: &mut Frame, label: &str, row: Rect, width: f32, theme: &Theme) {
    if label.is_empty() {
        return;
    }
    let metrics = frame.cell_metrics();
    let y = (row.y + (row.height - metrics.height) / 2.0).round();
    let clip = Rect::new(row.x, y, width, metrics.height);
    frame.clipped(clip, |frame| {
        label::draw_label(frame, theme, label, Point::new(row.x, y), theme.muted);
    });
}

/// Draws a form's heading `title` in the text color at the foot of its
/// `row`, as wide as the row, in the frame's label font.
fn draw_heading(frame: &mut Frame, title: &str, row: Rect, theme: &Theme) {
    let metrics = frame.cell_metrics();
    let y = (row.y + row.height - metrics.height).round();
    let clip = Rect::new(row.x, y, row.width, metrics.height);
    frame.clipped(clip, |frame| {
        label::draw_label(frame, theme, title, Point::new(row.x, y), theme.foreground);
    });
}

/// Draws the surface `extras` asks for under an element at `rect`: its
/// own background and border in `theme`'s colors, its corners from the
/// theme's shape, with its role's look for `state` laid over them (the
/// pointer's light, a selection's fill when it has no background).
fn draw_surface<A>(
    frame: &mut Frame,
    rect: Rect,
    extras: &Extras<'_, A>,
    state: Interaction,
    theme: &Theme,
) {
    let surface = extras.surface;
    let scale = frame.scale_factor();
    if let Some(band) = surface.header {
        draw_header_band(frame, theme, rect, band.line);
    }
    let look = extras
        .role()
        .map(|role: ControlRole| theme.look(role, state, scale));
    let own_fill = surface.background.map(|token| theme.color(token));
    let fill = own_fill.or(look.and_then(|look| look.fill));
    let border = surface.border.map(|token| theme.color(token));
    let lit = look.is_some_and(|look| look.layer.is_some() || look.border.is_some());
    // A hairline is filled on whole pixels, one pixel thick wherever it
    // falls, rather than blurred across the two its edges cross.
    let sizing = &extras.sizing;
    if let (Some(color), None, Corners::Square, false) = (fill, border, surface.corners, lit)
        && [sizing.width, sizing.height].contains(&Some(Extent::Hairline))
    {
        let (left, top) = (rect.x.round(), rect.y.round());
        let right = (rect.x + rect.width).round().max(left + 1.0);
        let bottom = (rect.y + rect.height).round().max(top + 1.0);
        frame.fill_rect(Rect::new(left, top, right - left, bottom - top), color);
        return;
    }
    let corner_radius = corner_radius(surface.corners, theme, scale);
    if fill.is_some() || border.is_some() {
        // A border asked for shows even in a theme whose boxes have none.
        let width = theme.shape.border(scale).max((scale as f32).round());
        // Lifted, its shadow is the one every popup's box casts.
        let shadow = surface
            .lifted
            .then(|| {
                let fill = fill.unwrap_or(theme.background);
                let border = border.unwrap_or(theme.border);
                theme.shape.floating_box(fill, border, scale).shadow
            })
            .flatten();
        let style = BoxStyle {
            border: border.map(|color| Border {
                color: color.into(),
                width,
            }),
            corner_radius,
            fill: fill.map_or(theme.background.with_alpha(0), Into::into),
            shadow,
        };
        frame.draw_box(rect, &style);
    }
    if let Some(look) = look.filter(|_| lit) {
        // The light over the element's own fill, in the element's corners.
        let light = Look {
            corner_radius,
            fill: None,
            ..look
        };
        frame.draw_look(rect, &light);
    }
}

/// The part of `rect` in sight inside the scrolling container `scroll`, if
/// any, or `None` when it is scrolled out of sight.
pub(super) fn shown_part(rect: Rect, scroll: Option<ScrollContext>) -> Option<Rect> {
    match scroll {
        Some(scroll) => rect.intersection(&scroll.viewport),
        None => Some(rect),
    }
}

/// Whether element `index` of `flat`, or any element holding it, has a
/// tooltip, which then speaks for its text.
fn has_tooltip_above<A>(flat: &[Flat<'_, A>], index: usize) -> bool {
    let mut at = Some(index);
    while let Some(index) = at {
        if flat[index].tooltip.is_some() {
            return true;
        }
        at = flat[index].parent;
    }
    false
}

/// Whether `node` takes the pointer, or the keyboard for a press, in a
/// region of its own.
pub(super) fn has_region<A>(node: &Flat<'_, A>) -> bool {
    node.extras
        .as_ref()
        .is_some_and(|extras| extras.has_region())
}
