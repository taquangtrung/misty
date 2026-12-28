//! What a step does with an input or a screen reader action: whom it goes
//! to, which callbacks it queues, and what lights or shows its tooltip under
//! the pointer.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use super::super::super::app::access::AccessAction;
use super::super::super::app::context::{DragOut, EventCx};
use super::super::super::app::focus::{FocusId, Route};
use super::super::super::app::widget::{Response, Widget};
use super::super::super::base::clock;
use super::super::super::base::cursor::CursorIcon;
use super::super::super::base::geometry::Point;
use super::super::super::base::key::{Key, KeyCode, Mods};
use super::super::super::base::motion::HoverFade;
use super::super::super::input::event::{Input, PointerButton};
use super::super::super::platform::window_id::WindowId;
use super::super::super::widgets::drag::FileDropped;
use super::super::super::widgets::hints::HintsResponse;
use super::super::super::widgets::scroll_view::ScrollView;
use super::super::app::{App, AppCx, Asks};
use super::super::bars::SplitBox;
use super::super::controls::call;
use super::super::element::{Dismissal, MenuRequest};
use super::super::host::{Host, WindowHost};
use super::super::node::{Call, ControlDrag, layer_id, over_id};
use super::super::region::{RegionBox, RegionCx, region_id};
use super::flatten::flatten;
use super::paint::has_region;
use super::{CONTEXT_MENU_KEY, FlatKind, Shaped, Store, Tree};

// ========================================================================
// Store Implementations
// ========================================================================

impl Store {
    /// Hands `input`, which came to `app`'s `window`, to the tree as
    /// [`Store::host_input`] does. Returns what the app asked of the
    /// runtime.
    pub(crate) fn input<A: App>(
        &mut self,
        app: &mut A,
        window: WindowId,
        input: &Input,
        cx: EventCx<'_>,
    ) -> Asks {
        self.host_input(&mut WindowHost { app, window }, input, cx)
            .0
    }

    /// Hands `input` to the element of `host`'s tree it is for through
    /// `cx`, runs the callbacks it made on the host's state, and passes a
    /// key no element took to [`Host::key`]. Returns what the host asked
    /// of the runtime, and whether the tree or the host used `input`.
    pub(crate) fn host_input<H: Host>(
        &mut self,
        host: &mut H,
        input: &Input,
        cx: EventCx<'_>,
    ) -> (Asks, bool) {
        // A pointer passing over what does not react to it leaves the
        // window as it was; any other input may change anything.
        // The tree takes it as it was laid out, the app as it came.
        let came = input;
        let input = self.flip.input(came);
        let input = &*input;
        let mut host_cx = cx;
        let mut cx = host_cx.flipped(self.flip);
        let mut changed = !matches!(input, Input::PointerMoved(_))
            || self.drag.is_dragging()
            || self.control_drag.is_some()
            || self.inspector.is_on();
        if let Some(asks) = self.hints_input(host, input, &mut cx) {
            cx.request_redraw();
            return (asks, true);
        }
        changed |= self.follow_tooltip(input);
        self.follow_light(input);
        changed |= std::mem::take(&mut self.relit);
        self.file_drop.handle_event(input);
        let image_drop = match input {
            Input::PointerMoved(point) => Some(*point),
            _ => self.image_drop,
        };
        let image_drop = image_drop.filter(|_| cx.is_image_dragged_over());
        changed |= image_drop != self.image_drop;
        self.image_drop = image_drop;
        // Esc, and the window losing the keyboard, cancel a drag between
        // elements, whatever has the focus.
        let escape = input.key() == Some(Key::new(KeyCode::Esc, Mods::NONE));
        if self.drag.is_dragging() && (escape || *input == Input::FocusLost) {
            self.drag.cancel();
            if escape {
                cx.request_redraw();
                return (Asks::default(), true);
            }
        }
        let (route, calls, close, took_key, trap_passes) = {
            let tree = flatten(host.view(), self.scope, self.remembered());
            self.sync(&tree);
            let flat = &tree.flat;
            let trap_passes = self.traps.last().is_some_and(|trap| {
                tree.layers
                    .iter()
                    .any(|layer| layer.keys_to_app && flat[layer.root].id == *trap)
            });
            let mut places: HashMap<FocusId, usize> = flat
                .iter()
                .enumerate()
                .map(|(index, node)| (node.id, index))
                .collect();
            // A region a control takes the pointer over is the control's.
            for (id, _) in &self.overs {
                if let Some(&index) = places.get(id) {
                    places.insert(over_id(*id), index);
                }
            }
            // An element's region is the element's.
            for (index, node) in flat.iter().enumerate() {
                if has_region(node) {
                    places.insert(region_id(node.id), index);
                }
            }
            // An open popup's trap is its control's.
            if !self.traps.is_empty() {
                for (index, node) in flat.iter().enumerate() {
                    let layer = layer_id(node.id);
                    if matches!(node.kind, FlatKind::Control(_)) && self.traps.contains(&layer) {
                        places.insert(layer, index);
                    }
                }
            }
            let mut calls: Vec<Call<H::State>> = Vec::new();
            let mut close = false;
            let mut dropped = None;
            let widgets = &mut self.widgets;
            let drag = &mut self.drag;
            let control_drag = &mut self.control_drag;
            let drag_data = &mut self.drag_data;
            let drag_label = &mut self.drag_label;
            let scale = self.scale.unwrap_or(1.0);
            let area = self.area;
            let route = self.focus.dispatch(input, |id, input| {
                let Some(node) = places.get(&id).map(|index| &flat[*index]) else {
                    return false;
                };
                if id == region_id(node.id) {
                    let region = widgets.get::<RegionBox>(id);
                    let (Some(region), Some(extras)) = (region, &node.extras) else {
                        return false;
                    };
                    let mut rcx = RegionCx {
                        area,
                        cx: &mut cx,
                        drag: &mut *drag,
                        drag_data: &mut *drag_data,
                        drag_label: &mut *drag_label,
                        scale,
                    };
                    let answer = region.handle(extras, input, &mut rcx);
                    calls.extend(answer.calls);
                    dropped = dropped.take().or(answer.dropped);
                    changed |= answer.used;
                    return answer.used;
                }
                match &node.kind {
                    FlatKind::Control(control) => {
                        let Some(widget) = widgets.control(node.id, &**control) else {
                            return false;
                        };
                        let answer = control.handle(widget, input, &mut cx);
                        calls.extend(answer.call);
                        close |= answer.close;
                        changed |= answer.drag.is_some();
                        match answer.drag {
                            Some(ControlDrag::Moving(moving)) => *control_drag = Some(moving),
                            Some(ControlDrag::Dropped(dropped_here)) => {
                                *control_drag = None;
                                dropped = dropped.take().or(Some(dropped_here));
                            }
                            Some(ControlDrag::Ended) => *control_drag = None,
                            None => {}
                        }
                        answer.used
                    }
                    FlatKind::Container(_) => widgets
                        .get::<ScrollView>(node.id)
                        .is_some_and(|scroll| !scroll.handle(input, &mut cx).is_ignored()),
                    FlatKind::Split(shape) => {
                        let Some(split) = widgets.get::<SplitBox>(node.id) else {
                            return false;
                        };
                        let (used, ratio) = split.follow(input, &mut cx);
                        if let Some(ratio) = ratio {
                            calls.extend(call(shape.on_resize.as_ref(), ratio));
                        }
                        used
                    }
                    FlatKind::Text(_) => false,
                }
            });
            if let Input::PointerMoved(point) = input
                && self.drag.is_dragging()
                && cx.can_drag_out(*point)
                && let Some(theme) = &self.theme
                && let Some(data) = self.drag_data.take()
            {
                self.drag.cancel();
                cx.drag_out(DragOut {
                    data,
                    label: std::mem::take(&mut self.drag_label),
                    theme: theme.clone(),
                });
            }
            if let Some(dropped) = dropped
                && let Some((rect, index)) =
                    self.drop_target(flat, dropped.position, &dropped.payload)
            {
                let node = &flat[index];
                if let Some(target) = node.extras.as_ref().and_then(|e| e.drop.as_ref()) {
                    let on_drop = Rc::clone(&target.on_drop);
                    let point =
                        Point::new(dropped.position.x - rect.x, dropped.position.y - rect.y);
                    let payload = dropped.payload;
                    calls.push(Box::new(move |state: &mut H::State| {
                        on_drop(state, payload.as_ref(), point);
                    }));
                } else if let FlatKind::Control(control) = &node.kind
                    && let Some(widget) = self.widgets.control_ref(node.id, &**control)
                {
                    let payload = dropped.payload.as_ref();
                    calls.extend(control.drop_call(widget, payload, dropped.position));
                }
            }
            let request = self.context_request(&tree, &places, input, route);
            let mut took_key = request.is_some_and(|(_, request)| request.by_key);
            // The innermost modal layer may take a key its elements left.
            if let Input::Key(key) = input
                && !took_key
                && route == Route::Trapped
                && let Some(apply) = self.traps.last().and_then(|trap| {
                    let layer = tree
                        .layers
                        .iter()
                        .find(|layer| flat[layer.root].id == *trap)?;
                    (layer.on_key.as_ref()?)(*key, self.area, scale)
                })
            {
                calls.push(apply);
                took_key = true;
            }
            // The innermost modal layer the user puts away hears how.
            if !took_key && let Some(dismissal) = self.dismissal(&tree, input, route) {
                calls.push(dismissal);
                took_key = true;
            }
            if let Some((index, request)) = request {
                calls.extend(call(tree.flat[index].context.as_ref(), request));
            }
            (route, calls, close, took_key, trap_passes)
        };
        let ran = !calls.is_empty();
        for call in calls {
            call(host.state());
        }
        if changed || ran {
            cx.request_redraw();
        }
        // A key moving the focus is used only where there is a focus to
        // move.
        let mut used = ran
            || took_key
            || match route {
                Route::Delivered(_) | Route::Trapped => true,
                Route::Moved => !self.focus.tab_stops().is_empty(),
                Route::Unhandled => false,
            };
        let mut app_cx = AppCx::new(host_cx);
        let asked_close = close || matches!(input, Input::CloseRequested);
        if asked_close && host.close_requested(&mut app_cx) {
            app_cx.close_window();
        }
        match came {
            Input::AppearanceChanged(appearance) => host.follow_appearance(*appearance),
            Input::FocusGained => host.focus_changed(true),
            Input::FocusLost => host.focus_changed(false),
            Input::FileDropped(file) if route == Route::Unhandled => {
                let file = FileDropped {
                    path: file.path.clone(),
                    position: file.position,
                };
                host.file_dropped(file, &mut app_cx);
            }
            // Tab moves the focus, but in a window with nothing to focus
            // it is the app's like any other key.
            // A modal layer that hands its keys on gives the app those its
            // elements left.
            Input::Key(key)
                if !took_key
                    && (route == Route::Unhandled
                        || (route == Route::Trapped && trap_passes)
                        || (route == Route::Moved && self.focus.tab_stops().is_empty())) =>
            {
                used |= host.key(*key, &mut app_cx);
            }
            Input::KeyReleased(key) if matches!(route, Route::Unhandled | Route::Trapped) => {
                host.key_released(*key, &mut app_cx);
            }
            _ => {}
        }
        if host.should_exit() {
            app_cx.exit();
        }
        (app_cx.asks(), used)
    }

    /// Does what a screen reader's `action` on `app`'s `window` asks:
    /// focuses the widget it names, or hands it to the control it is for
    /// (inside the innermost trap while one is open), running the callback
    /// the change makes. Returns what the app asked of the runtime.
    pub(crate) fn access_action<A: App>(
        &mut self,
        app: &mut A,
        window: WindowId,
        action: AccessAction,
    ) -> Asks {
        self.act(&mut WindowHost { app, window }, action).0
    }

    /// Does what `action` asks, as [`Store::access_action`] describes;
    /// returns what the app asked and whether a widget took the action.
    pub(crate) fn act<H: Host>(&mut self, host: &mut H, action: AccessAction) -> (Asks, bool) {
        if let AccessAction::Focus(id) = action {
            self.focus.focus(id);
            return (Asks::default(), true);
        }
        let call = {
            let tree = flatten(host.view(), self.scope, self.remembered());
            self.sync(&tree);
            let range = self.trapped_range(&tree);
            let widgets = &mut self.widgets;
            // A press on a region a screen reader clicked.
            let pressed = tree.flat[range.clone()].iter().find_map(|node| {
                let AccessAction::Click(target) = action else {
                    return None;
                };
                let extras = node
                    .extras
                    .as_ref()
                    .filter(|_| target == region_id(node.id))?;
                let region = widgets.get::<RegionBox>(target)?;
                call(extras.on_press.as_ref(), region.key_press())
            });
            let pressed = pressed.map(|pressed| (Some(pressed), false));
            pressed.or_else(|| {
                tree.flat[range].iter().find_map(|node| {
                    let FlatKind::Control(control) = &node.kind else {
                        return None;
                    };
                    let widget = widgets.control(node.id, &**control)?;
                    let answer = control.act(widget, node.id, action.clone());
                    answer.used.then_some((answer.call, answer.close))
                })
            })
        };
        let close = call.as_ref().is_some_and(|(_, close)| *close);
        let used = call.is_some();
        if let Some((Some(call), _)) = call {
            call(host.state());
        }
        let asks = Asks {
            close,
            exit: host.should_exit(),
            focus: None,
            hints: false,
            inspector: false,
        };
        (asks, used)
    }

    /// The app's parts the last frame drew, top first: those over `point`,
    /// or every one for `None` (a key), none under a modal layer, each
    /// named once.
    pub(crate) fn app_regions_at(&self, point: Option<Point>) -> Vec<u32> {
        let point = point.map(|point| self.flip.point(point));
        let mut keys: Vec<u32> = Vec::new();
        for (key, rect) in self.app_regions.iter().rev() {
            let over = point.is_none_or(|point| rect.contains(point));
            if over && !keys.contains(key) {
                keys.push(*key);
            }
        }
        keys
    }

    /// The pointer's shape over `point`, as last drawn: that of a drag
    /// holding the pointer, else of the topmost thing there, the arrow for
    /// one with none of its own; `None` where nothing that takes the
    /// pointer was drawn.
    pub(crate) fn cursor_at(&self, point: Point) -> Option<CursorIcon> {
        self.shape_at(self.flip.point(point))
            .map(|icon| self.flip.icon(icon))
    }

    /// The pointer's shape over `point`, as laid out.
    fn shape_at(&self, point: Point) -> Option<CursorIcon> {
        let ask = |shaped: &Shaped| self.widgets.stored(shaped.id)?.cursor_at(point);
        let held = self
            .shapes
            .iter()
            .filter(|shaped| !shaped.rect.contains(point))
            .find_map(ask);
        if held.is_some() {
            return held;
        }
        let mut under = self
            .shapes
            .iter()
            .rev()
            .filter(|shaped| shaped.rect.contains(point));
        under.find_map(|shaped| match (ask(shaped), shaped.through) {
            (Some(icon), _) => Some(icon),
            (None, true) => None,
            (None, false) => Some(CursorIcon::Default),
        })
    }

    /// Whether a finger moved from `point` drags what the last frame drew
    /// there rather than scrolling it.
    pub(crate) fn drags_at(&self, point: Point) -> bool {
        let point = self.flip.point(point);
        let mut under = self
            .shapes
            .iter()
            .rev()
            .filter(|shaped| shaped.rect.contains(point));
        let answer = under.find_map(|shaped| {
            let drags = self
                .widgets
                .stored(shaped.id)
                .is_some_and(|widget| widget.drags_at(point));
            (drags || !shaped.through).then_some(drags)
        });
        answer.unwrap_or(false)
    }

    /// Follows the pointer after `input` to the element that lights under
    /// it, and the left button to the one it went down on.
    fn follow_light(&mut self, input: &Input) {
        match input {
            Input::PointerMoved(point) => {
                self.pointer = Some(*point);
                self.relight();
            }
            // Leaving the window puts every light out at once: nothing is
            // under the pointer to fade toward.
            Input::PointerLeft => {
                self.pointer = None;
                self.pressed = None;
                self.light = HoverFade::default();
                self.relight();
            }
            Input::PointerButton(button) if button.button == PointerButton::Left => {
                self.pressed = match button.pressed {
                    true => self.hover,
                    false => None,
                };
            }
            _ => {}
        }
    }

    /// Finds again what lights under the pointer, as the last frame drew
    /// it: the innermost element that lights is the hover, and the others
    /// under it hold it. Fades the hover in and the rest out when that
    /// changed.
    pub(super) fn relight(&mut self) {
        let under: Vec<FocusId> = match self.pointer {
            Some(point) => self.lights[self.lights_covered..]
                .iter()
                .filter(|(rect, _)| rect.contains(point))
                .map(|&(_, id)| id)
                .collect(),
            None => Vec::new(),
        };
        let (hover, holding) = match under.split_last() {
            Some((&hover, holding)) => (Some(hover), holding.to_vec()),
            None => (None, Vec::new()),
        };
        self.relit |= holding != self.holding || hover != self.hover;
        self.holding = holding;
        if hover != self.hover {
            self.hover = hover;
            self.light.set_hovered(hover, clock::now());
        }
    }

    /// Shows the tooltip of the element under the pointer after `input`
    /// moved it, hides it when the pointer left, and puts it away for a
    /// press, a scroll, or a key until the pointer rests on something else.
    /// Returns whether one that was showing is gone.
    fn follow_tooltip(&mut self, input: &Input) -> bool {
        match input {
            Input::PointerMoved(point) => {
                let tip = self.tips[self.tips_covered..]
                    .iter()
                    .rev()
                    .find(|(rect, _)| rect.contains(*point));
                match tip {
                    Some((rect, help)) => {
                        self.tooltip.hover(*rect, help.as_str());
                        false
                    }
                    None => self.tooltip.leave(),
                }
            }
            Input::PointerLeft => self.tooltip.leave(),
            // Put away, and kept away while the pointer rests where it was.
            Input::Key(_) | Input::PointerButton(_) | Input::Wheel(_) => self.tooltip.dismiss(),
            Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::TextDropped(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::KeyReleased(_) => false,
        }
    }

    /// The element of `tree` whose context menu `input` asks for, and
    /// where it opens: a right press asks the innermost element under the
    /// pointer that has a callback, outside any modal layer over it, and
    /// Shift+F10 that no control took asks the innermost one around the
    /// focused control, within its layer, opening under the control.
    /// `places` finds an element of `tree` by id.
    fn context_request<A>(
        &self,
        tree: &Tree<'_, A>,
        places: &HashMap<FocusId, usize>,
        input: &Input,
        route: Route,
    ) -> Option<(usize, MenuRequest)> {
        if let Some(press) = input.press(PointerButton::Right) {
            let point = press.position;
            let (_, id) = self.contexts[self.contexts_covered.min(self.contexts.len())..]
                .iter()
                .rev()
                .find(|(rect, _)| rect.contains(point))?;
            return Some((*places.get(id)?, MenuRequest::at(point)));
        }
        let asks = input.key() == Some(Key::new(KeyCode::F(CONTEXT_MENU_KEY), Mods::SHIFT))
            && matches!(route, Route::Unhandled | Route::Trapped);
        if !asks {
            return None;
        }
        let focused = self.focus.focused()?;
        let mut index = *places.get(&focused)?;
        loop {
            if tree.flat[index].context.is_some() {
                let (_, anchor) = self.hits.iter().find(|(id, _)| *id == focused)?;
                let anchor = *anchor;
                return Some((
                    index,
                    MenuRequest {
                        anchor,
                        by_key: true,
                    },
                ));
            }
            let is_layer_root = tree.layers.iter().any(|layer| layer.root == index);
            index = tree.flat[index].parent.filter(|_| !is_layer_root)?;
        }
    }

    /// The elements of `tree` a screen reader's action may reach: those
    /// of the innermost modal layer, or the control whose popup is the
    /// innermost trap, while a trap is open; all of them otherwise.
    fn trapped_range<A>(&self, tree: &Tree<'_, A>) -> Range<usize> {
        let Some(&trap) = self.traps.last() else {
            return 0..tree.flat.len();
        };
        if let Some(layer) = tree
            .layers
            .iter()
            .find(|layer| tree.flat[layer.root].id == trap)
        {
            return layer.root..layer.end;
        }
        tree.flat
            .iter()
            .position(|node| layer_id(node.id) == trap)
            .map_or(0..0, |index| index..index + 1)
    }

    /// Hands `input` to the hint labels while they show: a label typed
    /// presses its target (or gives it the keyboard, if it takes no
    /// click). Returns what the app asked, or `None` when the labels do
    /// not show, leaving `input` to the tree.
    fn hints_input<H: Host>(
        &mut self,
        host: &mut H,
        input: &Input,
        cx: &mut EventCx<'_>,
    ) -> Option<Asks> {
        match self.hints.handle(input, cx) {
            HintsResponse::Ignored => None,
            HintsResponse::Activated(index) => {
                let (target, clicks) = *self.hint_targets.get(index)?;
                self.hint_targets.clear();
                let (asks, used) = match clicks {
                    true => self.act(host, AccessAction::Click(target)),
                    false => (Asks::default(), false),
                };
                if !used {
                    self.focus.focus(target);
                }
                Some(asks)
            }
            HintsResponse::Cancelled | HintsResponse::Handled => {
                if !self.hints.is_active() {
                    self.hint_targets.clear();
                }
                Some(Asks::default())
            }
        }
    }

    /// What putting the innermost modal layer away runs, when `input`,
    /// which `route` took this far, does: Esc that none of its elements
    /// took, or a press outside where its root was drawn.
    fn dismissal<A: 'static>(
        &self,
        tree: &Tree<'_, A>,
        input: &Input,
        route: Route,
    ) -> Option<Call<A>> {
        let trap = self.traps.last()?;
        let layer = tree
            .layers
            .iter()
            .find(|layer| tree.flat[layer.root].id == *trap)?;
        let how = match input {
            Input::Key(key)
                if route == Route::Trapped && *key == Key::new(KeyCode::Esc, Mods::NONE) =>
            {
                Dismissal::Escape
            }
            Input::PointerButton(button) if button.pressed => {
                let (_, shown) = self.layer_areas.iter().find(|(id, _)| id == trap)?;
                if shown.iter().any(|rect| rect.contains(button.position)) {
                    return None;
                }
                Dismissal::PressOutside
            }
            _ => return None,
        };
        call(layer.on_dismiss.as_ref(), how)
    }
}
