//! [`ScrollView`]: a viewport onto content larger than its area, with a
//! thin scrollbar along each side the content overflows. The app keeps
//! the content: it tells the view the content's size with
//! [`ScrollView::set_content_size`], draws the view, which returns the
//! viewport left beside the scrollbars, and draws its content shifted up
//! and left by [`ScrollView::offset`] inside
//! [`Frame::clipped`](crate::Frame::clipped) to that viewport.
//!
//! Keys, while the app says the view is focused: Up and Down (`k` and `j`)
//! scroll a line, Left and Right (`h` and `l`) a line sideways, PageUp and
//! PageDown (Shift+Space and Space) a viewport less a line, Home and End
//! (`g g` and `G`, as in lists) to the top and the bottom. The wheel over the view
//! scrolls three lines a notch, a touchpad by its pixels, and with Shift
//! held the vertical wheel scrolls sideways. Each scrollbar is a
//! [`Scrollbar`], which says how it looks and how the pointer drags it.
//! Where the theme shows scrollbars only when wanted
//! ([`ScrollbarShow::Auto`]), they show while the pointer is over the view
//! or the view has the keyboard, then fade out.
//! Keys and wheel notches glide there (see [`SmoothScroll`]); call its
//! [`Widget::about_to_wait`](crate::Widget::about_to_wait) so each glide
//! gets its frames. While motion is reduced ([`EventCx::reduced_motion`])
//! scrolls jump instead.
//!
//! A scroll that cannot move (the view is at its edge, or the content
//! fits) is [`ScrollViewResponse::Ignored`], so a view nested in another lets
//! the outer one scroll.

use std::mem;
use std::time::Instant;

use accesskit::{Node, Role};

use super::super::app::context::EventCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::clock;
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods, vim_arrow};
use super::super::base::scroll::SmoothScroll;
use super::super::base::scrollbar::ScrollbarShow;
use super::super::base::theme::Theme;
use super::super::input::event::{Input, WheelDelta, WheelInput, wheel_lines};
use super::super::render::icon::logical;
use super::scrollbar::{ScrollMetrics, Scrollbar, ScrollbarResponse};

// ========================================================================
// Constants
// ========================================================================

/// How wide a scrollbar's track is, the strip taken from the viewport, in
/// logical pixels.
pub(crate) const TRACK_WIDTH: f32 = Scrollbar::TRACK_WIDTH;

/// The key that, pressed twice, goes to the top, as in lists.
const GO_PREFIX: char = 'g';

// ========================================================================
// Data Structures
// ========================================================================

/// A scrolled viewport onto content the app draws, with scrollbars.
#[derive(Clone, Debug, Default)]
pub struct ScrollView {
    /// The scrollbar along the bottom.
    bar_x: Scrollbar,
    /// The scrollbar down the right.
    bar_y: Scrollbar,
    /// Whether the scrollbars are left out, the viewport taking the whole
    /// view.
    bars_hidden: bool,
    /// The content's size, in physical pixels.
    content: Point,
    /// The offset the last frame was drawn at.
    drawn: Point,
    /// Whether the view has the keyboard.
    focused: bool,
    /// Whether `g` was pressed, so a second `g` goes to the top.
    go_pending: bool,
    /// Where the parts were drawn last, for the pointer.
    layout: Option<ScrollLayout>,
    /// How far past the view's right edge its vertical scrollbar may run,
    /// in physical pixels: the padding beside it that it sits in.
    outset: f32,
    /// Whether the pointer is over the view, its scrollbars held in sight.
    pointed: bool,
    /// The sideways offset, easing toward its target.
    scroll_x: SmoothScroll,
    /// The vertical offset, easing toward its target.
    scroll_y: SmoothScroll,
    /// When the scrollbars show, as the theme last drawn in said.
    show: ScrollbarShow,
}

/// What became of an input offered to a [`ScrollView`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ScrollViewResponse {
    /// The view used the input without scrolling (a press on a thumb).
    Handled,
    /// The input is not the view's, or it could not scroll.
    Ignored,
    /// The view scrolled: draw again.
    Scrolled,
}

/// Where a scroll view's parts were drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ScrollLayout {
    /// The whole view.
    area: Rect,
    /// The track of the scrollbar along the bottom, when the content is
    /// wider than the viewport.
    horizontal: Option<Rect>,
    /// How far a line scrolls: one cell row.
    line: f32,
    /// The display's scale factor.
    scale_factor: f64,
    /// The track of the scrollbar along the right, when the content is
    /// taller than the viewport.
    vertical: Option<Rect>,
    /// The part of the view the content shows in.
    viewport: Rect,
}

/// The direction a scrollbar scrolls.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Axis {
    /// Sideways, along the bottom.
    Horizontal,
    /// Up and down, along the right.
    Vertical,
}

// ========================================================================
// ScrollView Implementations
// ========================================================================

impl ScrollView {
    // ------------------------------------------------------------------
    // State
    // ------------------------------------------------------------------

    /// A view of no content yet, scrolled to the top left.
    pub fn new() -> Self {
        Self {
            bar_x: Scrollbar::horizontal(),
            ..Self::default()
        }
    }

    /// Sets how big the content is, in physical pixels. The offset is
    /// held inside the new size when the view is next drawn.
    pub fn set_content_size(&mut self, width: f32, height: f32) {
        self.content = Point::new(width.max(0.0), height.max(0.0));
    }

    /// How far the content is scrolled, as the last frame was drawn (the
    /// target before the first): draw it shifted left by `x` and up by `y`.
    pub fn offset(&self) -> Point {
        self.drawn
    }

    /// Where the view is going: the offset a glide under way ends at, or
    /// the offset itself while none is.
    pub fn target(&self) -> Point {
        Point::new(self.scroll_x.target(), self.scroll_y.target())
    }

    /// Puts the view at `offset` at once, held inside the content when
    /// the view is next drawn.
    pub fn scroll_to(&mut self, offset: Point) {
        self.scroll_x.jump_to(offset.x.max(0.0));
        self.scroll_y.jump_to(offset.y.max(0.0));
        self.drawn = Point::new(self.scroll_x.target(), self.scroll_y.target());
    }

    /// Scrolls the least that shows `rect` of the content (a focused child,
    /// a search match), gliding there: its top left edge when it is larger
    /// than the viewport. Does nothing before the first frame, when the
    /// viewport is not known yet.
    pub fn reveal(&mut self, rect: Rect) {
        let Some(layout) = self.layout else {
            return;
        };
        let now = clock::now();
        for axis in [Axis::Horizontal, Axis::Vertical] {
            let (start, length) = axis.span(rect);
            let (_, view) = axis.span(layout.viewport);
            let offset = self.motion(axis).target();
            let target = if start < offset || length > view {
                start
            } else if start + length > offset + view {
                start + length - view
            } else {
                offset
            };
            self.move_to(axis, target, true, now);
        }
    }

    /// Glides down (or up) to `y`, held inside the content; says whether
    /// that moved the view. Does nothing before the first frame.
    pub(crate) fn glide_to_y(&mut self, y: f32) -> bool {
        self.move_to(Axis::Vertical, y, true, clock::now())
    }

    /// Where the content is shown, as the last frame laid it out.
    pub(crate) fn viewport(&self) -> Option<Rect> {
        self.layout.map(|layout| layout.viewport)
    }

    /// Lets the vertical scrollbar run `outset` physical pixels past the
    /// view's right edge, in the padding beside it, from the next frame;
    /// the viewport then takes the width the scrollbar would have.
    pub(crate) fn set_outset(&mut self, outset: f32) {
        self.outset = outset.max(0.0);
    }

    /// What the view takes the pointer over, as the last frame laid it
    /// out: its viewport and its vertical scrollbar, wherever that runs.
    pub(crate) fn pointer_area(&self) -> Option<Rect> {
        self.layout.map(|layout| match layout.vertical {
            Some(track) => Rect::new(
                layout.viewport.x,
                layout.viewport.y,
                track.x + track.width - layout.viewport.x,
                layout.viewport.height,
            ),
            None => layout.viewport,
        })
    }

    /// Leaves the scrollbars out (`true`), the viewport taking the whole
    /// view, which still scrolls by keys and the wheel; or shows them
    /// again.
    pub(crate) fn set_bars_hidden(&mut self, hidden: bool) {
        self.bars_hidden = hidden;
        self.bar_x.clear();
        self.bar_y.clear();
    }

    /// Scrolls down by `delta` pixels (up for negative), gliding there,
    /// held inside the content; says whether that moved the view, so
    /// `false` at the edge it went toward. Does nothing before the first
    /// frame.
    pub(crate) fn scroll_by(&mut self, delta: f32) -> bool {
        let target = self.scroll_y.target() + delta;
        self.move_to(Axis::Vertical, target, true, clock::now())
    }

    /// Makes scrolls jump (`true`) rather than glide, as the window's
    /// reduced-motion preference says; turning it on ends a glide under
    /// way.
    fn follow_reduced_motion(&mut self, reduced_motion: bool) {
        self.scroll_x.set_reduced_motion(reduced_motion);
        self.scroll_y.set_reduced_motion(reduced_motion);
    }

    /// Describes the view as last drawn to screen readers as `id`: a scroll
    /// view saying how far it is scrolled each way and how far it can be.
    /// Nothing before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(layout) = &self.layout else {
            return;
        };
        let mut node = Node::new(Role::ScrollView);
        let max = self.max_offset(layout);
        node.set_scroll_x(f64::from(self.drawn.x));
        node.set_scroll_x_min(0.0);
        node.set_scroll_x_max(f64::from(max.x));
        node.set_scroll_y(f64::from(self.drawn.y));
        node.set_scroll_y_min(0.0);
        node.set_scroll_y_max(f64::from(max.y));
        frame.access(id, layout.area, node);
    }

    // ------------------------------------------------------------------
    // Input
    // ------------------------------------------------------------------

    /// Reacts to `key` while focused, as the module documentation lists.
    fn handle_key(&mut self, key: Key, vim: bool) -> ScrollViewResponse {
        let Some(layout) = self.layout.filter(|_| self.focused) else {
            return ScrollViewResponse::Ignored;
        };
        let page = (layout.viewport.height - layout.line).max(layout.line);
        let plain = key.mods == Mods::NONE;
        let shifted = key.mods == Mods::SHIFT;
        let now = clock::now();
        let go_pending = mem::take(&mut self.go_pending);
        let (axis, target) = match vim_arrow(key.code, vim) {
            KeyCode::Char(GO_PREFIX) if plain && vim && go_pending => (Axis::Vertical, 0.0),
            KeyCode::Char(GO_PREFIX) if plain && vim => {
                self.go_pending = true;
                return ScrollViewResponse::Handled;
            }
            KeyCode::Char(' ') if shifted => (Axis::Vertical, self.scroll_y.target() - page),
            KeyCode::Up if plain => (Axis::Vertical, self.scroll_y.target() - layout.line),
            KeyCode::Down if plain => (Axis::Vertical, self.scroll_y.target() + layout.line),
            KeyCode::Left if plain => (Axis::Horizontal, self.scroll_x.target() - layout.line),
            KeyCode::Right if plain => (Axis::Horizontal, self.scroll_x.target() + layout.line),
            KeyCode::PageUp if plain => (Axis::Vertical, self.scroll_y.target() - page),
            KeyCode::PageDown | KeyCode::Char(' ') if plain => {
                (Axis::Vertical, self.scroll_y.target() + page)
            }
            KeyCode::Home if plain => (Axis::Vertical, 0.0),
            KeyCode::End if plain => (Axis::Vertical, f32::INFINITY),
            KeyCode::Char('G') if plain && vim => (Axis::Vertical, f32::INFINITY),
            KeyCode::Backspace
            | KeyCode::Char(_)
            | KeyCode::Delete
            | KeyCode::Down
            | KeyCode::End
            | KeyCode::Enter
            | KeyCode::Esc
            | KeyCode::F(_)
            | KeyCode::Home
            | KeyCode::Insert
            | KeyCode::Left
            | KeyCode::PageDown
            | KeyCode::PageUp
            | KeyCode::Right
            | KeyCode::Tab
            | KeyCode::Up => return ScrollViewResponse::Ignored,
        };
        scroll_response(self.move_to(axis, target, true, now))
    }

    /// Scrolls by the wheel `wheel` over the view.
    fn handle_wheel(&mut self, wheel: &WheelInput) -> ScrollViewResponse {
        let Some(layout) = self.layout.filter(|layout| {
            layout.area.contains(wheel.position)
                || layout
                    .vertical
                    .is_some_and(|track| track.contains(wheel.position))
        }) else {
            return ScrollViewResponse::Ignored;
        };
        let (delta, glide) = match wheel.delta {
            WheelDelta::Lines(lines) => (lines, true),
            WheelDelta::Pixels(pixels) => (pixels, false),
        };
        let scale = match wheel.delta {
            WheelDelta::Lines(_) => wheel_lines() * layout.line,
            WheelDelta::Pixels(_) => 1.0,
        };
        let (x, y) = match wheel.mods.contains(Mods::SHIFT) {
            true => (delta.x + delta.y, 0.0),
            false => (delta.x, delta.y),
        };
        let now = clock::now();
        // A positive delta moves the content right and down, toward the
        // top left.
        let across = self.scroll_x.target() - x * scale;
        let down = self.scroll_y.target() - y * scale;
        let moved_x = self.move_to(Axis::Horizontal, across, glide, now);
        let moved_y = self.move_to(Axis::Vertical, down, glide, now);
        scroll_response(moved_x || moved_y)
    }

    /// Reacts to pointer `input`: offers it to the scrollbars, which drag
    /// the view, and scrolls by the wheel.
    fn handle_pointer(&mut self, input: &Input, cx: &mut EventCx<'_>) -> ScrollViewResponse {
        if let Input::Wheel(wheel) = input {
            return self.handle_wheel(wheel);
        }
        let now = clock::now();
        match input {
            Input::PointerMoved(point) => self.set_pointed(self.is_over(*point), cx),
            Input::PointerLeft => self.set_pointed(false, cx),
            _ => {}
        }
        let mut response = ScrollViewResponse::Ignored;
        for axis in [Axis::Vertical, Axis::Horizontal] {
            match self.bar_mut(axis).handle(input, now) {
                ScrollbarResponse::ScrollTo(target) => {
                    let moved = self.move_to(axis, target, false, now);
                    if moved {
                        self.drawn = Point::new(self.scroll_x.target(), self.scroll_y.target());
                    }
                    response = match moved {
                        true => ScrollViewResponse::Scrolled,
                        false => ScrollViewResponse::Handled,
                    };
                }
                ScrollbarResponse::Took => response = ScrollViewResponse::Handled,
                ScrollbarResponse::Changed => cx.request_redraw(),
                _ => {}
            }
        }
        response
    }

    /// Notes whether the pointer is over the view, drawing again when that
    /// changed and there is a scrollbar to show or fade.
    fn set_pointed(&mut self, pointed: bool, cx: &mut EventCx<'_>) {
        let changed = mem::replace(&mut self.pointed, pointed) != pointed;
        let has_bar = self.bar_x.track().is_some() || self.bar_y.track().is_some();
        if changed && has_bar && self.show == ScrollbarShow::Auto {
            cx.request_redraw();
        }
    }

    // ------------------------------------------------------------------
    // Geometry
    // ------------------------------------------------------------------

    /// Whether `point` is over the view, as the last frame laid it out.
    fn is_over(&self, point: Point) -> bool {
        self.layout
            .is_some_and(|layout| layout.area.contains(point))
            || self.pointer_area().is_some_and(|area| area.contains(point))
    }

    /// Moves the offset along `axis` to `target`, held inside the content,
    /// gliding when `glide`; says whether the target changed.
    fn move_to(&mut self, axis: Axis, target: f32, glide: bool, now: Instant) -> bool {
        let max = self
            .layout
            .map_or(0.0, |layout| axis.pick(self.max_offset(&layout)));
        let target = target.clamp(0.0, max);
        let motion = self.motion_mut(axis);
        if target == motion.target() {
            return false;
        }
        match glide {
            true => motion.scroll_to(target, now),
            false => motion.jump_to(target),
        }
        true
    }

    /// The farthest the content scrolls each way in `layout`.
    fn max_offset(&self, layout: &ScrollLayout) -> Point {
        Point::new(
            (self.content.x - layout.viewport.width).max(0.0),
            (self.content.y - layout.viewport.height).max(0.0),
        )
    }

    /// The scrollbar along `axis`, to change.
    fn bar_mut(&mut self, axis: Axis) -> &mut Scrollbar {
        match axis {
            Axis::Horizontal => &mut self.bar_x,
            Axis::Vertical => &mut self.bar_y,
        }
    }

    /// The easing of the offset along `axis`.
    fn motion(&self, axis: Axis) -> &SmoothScroll {
        match axis {
            Axis::Horizontal => &self.scroll_x,
            Axis::Vertical => &self.scroll_y,
        }
    }

    /// The easing of the offset along `axis`, to change.
    fn motion_mut(&mut self, axis: Axis) -> &mut SmoothScroll {
        match axis {
            Axis::Horizontal => &mut self.scroll_x,
            Axis::Vertical => &mut self.scroll_y,
        }
    }

    // ------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------

    /// Lays the view out in `area` of `frame` as of `now`, holding the
    /// offset inside the content, and draws its scrollbars; returns the
    /// viewport.
    pub(crate) fn draw_at(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        theme: &Theme,
        now: Instant,
    ) -> Rect {
        self.follow_reduced_motion(frame.reduced_motion());
        let scale_factor = frame.scale_factor();
        let track = match self.bars_hidden {
            true => 0.0,
            false => logical(TRACK_WIDTH, scale_factor),
        };
        let layout = lay_out(
            area,
            self.content,
            track,
            self.outset,
            frame.cell_metrics().height,
            scale_factor,
        );
        self.layout = Some(layout);
        let max = self.max_offset(&layout);
        for (motion, max) in [(&mut self.scroll_x, max.x), (&mut self.scroll_y, max.y)] {
            if motion.target() > max {
                motion.jump_to(max);
            }
        }
        self.drawn = Point::new(
            self.scroll_x.position(now).round(),
            self.scroll_y.position(now).round(),
        );
        self.show = theme.scrollbar_show;
        let held = self.pointed || self.focused;
        for axis in [Axis::Vertical, Axis::Horizontal] {
            let metrics = ScrollMetrics::new(
                axis.pick(self.content),
                axis.span(layout.viewport).1,
                axis.pick(self.drawn),
            );
            let track = axis.track(&layout).filter(|_| !self.bars_hidden);
            let bar = self.bar_mut(axis);
            match track {
                Some(track) => bar.set(track, metrics, scale_factor, now),
                None => bar.clear(),
            }
            bar.set_held(held, now);
            bar.draw(frame, theme, now);
        }
        layout.viewport
    }
}

impl Widget for ScrollView {
    type Output = Rect;
    type Response = ScrollViewResponse;

    /// Reacts to `input`: keys while focused, the wheel over the view, and
    /// the pointer on its scrollbars, as the module documentation lists.
    /// Asks for a redraw whenever it scrolled or used the input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> ScrollViewResponse {
        self.follow_reduced_motion(cx.reduced_motion());
        let response = match input {
            Input::Key(key) => self.handle_key(*key, cx.key_scheme().vim),
            Input::KeyReleased(_)
            | Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::TextDropped(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::PointerButton(_)
            | Input::PointerLeft
            | Input::PointerMoved(_)
            | Input::Wheel(_) => self.handle_pointer(input, cx),
        };
        if !response.is_ignored() {
            cx.request_redraw();
        }
        response
    }

    /// Draws the scrollbars the content needs inside `area` and returns the
    /// viewport left for the content.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        self.draw_at(frame, area, theme, clock::now())
    }

    /// Tells the view whether it has the keyboard; it takes keys only
    /// while it does.
    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    /// Whether the view has the keyboard, as the app last said.
    fn is_focused(&self) -> bool {
        self.focused
    }

    /// Asks for the next frame of a glide or a scrollbar's fade still under
    /// way, returning when it is due; `None` at rest. Call it from
    /// [`Application::about_to_wait`](crate::Application::about_to_wait).
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        self.follow_reduced_motion(cx.reduced_motion());
        // Frames are drawn at whole pixels; the last one drawn may have been
        // a step short of the end.
        let target = Point::new(
            self.scroll_x.target().round(),
            self.scroll_y.target().round(),
        );
        let now = clock::now();
        let fade = [self.bar_x, self.bar_y]
            .iter()
            .filter_map(|bar| bar.next_frame(self.show, now))
            .min();
        let glide = (self.drawn != target).then(|| {
            [self.scroll_x, self.scroll_y]
                .iter()
                .filter_map(|motion| motion.next_frame(now))
                .min()
                .unwrap_or(now)
        });
        let next = [glide, fade].into_iter().flatten().min()?;
        cx.request_redraw_at(next);
        Some(next)
    }
}

impl Response for ScrollViewResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// Axis Implementations
// ========================================================================

impl Axis {
    /// The part of `point` along this axis.
    fn pick(self, point: Point) -> f32 {
        match self {
            Self::Horizontal => point.x,
            Self::Vertical => point.y,
        }
    }

    /// Where `rect` starts along this axis, and how long it is.
    fn span(self, rect: Rect) -> (f32, f32) {
        match self {
            Self::Horizontal => (rect.x, rect.width),
            Self::Vertical => (rect.y, rect.height),
        }
    }

    /// The track of this axis's scrollbar in `layout`, if it has one.
    fn track(self, layout: &ScrollLayout) -> Option<Rect> {
        match self {
            Self::Horizontal => layout.horizontal,
            Self::Vertical => layout.vertical,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `Scrolled` when the view `moved`, else `Ignored`.
fn scroll_response(moved: bool) -> ScrollViewResponse {
    match moved {
        true => ScrollViewResponse::Scrolled,
        false => ScrollViewResponse::Ignored,
    }
}

/// Lays out a view of `content` in `area`: a track `track` wide along each
/// side the content overflows (along the bottom taking room from the
/// right one's need, and the other way round), the rest the viewport. The
/// right track ends `outset` past the area's right edge, in the padding
/// there, and takes from the viewport only what the outset leaves it.
fn lay_out(
    area: Rect,
    content: Point,
    track: f32,
    outset: f32,
    line: f32,
    scale_factor: f64,
) -> ScrollLayout {
    let taken = (track - outset).max(0.0);
    let mut vertical = content.y > area.height;
    let horizontal = content.x > area.width - if vertical { taken } else { 0.0 };
    vertical = content.y > area.height - if horizontal { track } else { 0.0 };
    let width = (area.width - if vertical { taken } else { 0.0 }).max(0.0);
    let height = (area.height - if horizontal { track } else { 0.0 }).max(0.0);
    let viewport = Rect::new(area.x, area.y, width, height);
    let right = area.x + area.width + outset;
    ScrollLayout {
        area,
        horizontal: horizontal.then(|| Rect::new(area.x, area.y + height, width, track)),
        line,
        scale_factor,
        vertical: vertical.then(|| Rect::new(right - track, area.y, track, height)),
        viewport,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::app::offscreen;
    use crate::base::color::Rgba;
    use crate::base::key::parse_key;
    use crate::input::event::{ButtonInput, PointerButton};
    use crate::testing::{TestWindow, ui_text};

    const AREA: Rect = Rect::new(0.0, 0.0, 200.0, 100.0);

    /// A window `width` by `height` whose motion is reduced, so scrolls
    /// jump.
    fn still(width: u32, height: u32) -> TestWindow {
        let mut window = TestWindow::keyboard_first(width, height);
        window.set_reduced_motion(true);
        window
    }

    /// A view of content 150 wide and 1000 tall (so only a vertical bar
    /// shows), drawn in [`AREA`] of `window`.
    fn view(window: &TestWindow) -> ScrollView {
        let mut view = ScrollView::new();
        view.set_content_size(150.0, 1000.0);
        draw(&mut view, window);
        view
    }

    fn draw(view: &mut ScrollView, window: &TestWindow) -> Rect {
        let mut frame = window.frame();
        view.draw(&mut frame, AREA, &Theme::dark())
    }

    fn key(spec: &str) -> Input {
        Input::Key(parse_key(spec).expect("a valid key"))
    }

    #[test]
    fn test_a_bar_shows_only_along_a_side_the_content_overflows() {
        let only_tall = lay_out(AREA, Point::new(150.0, 1000.0), 10.0, 0.0, 16.0, 1.0);
        assert_eq!(only_tall.viewport, Rect::new(0.0, 0.0, 190.0, 100.0));
        assert_eq!(only_tall.horizontal, None);
        // 195 fits 200 but not the 190 left beside the vertical bar.
        let both = lay_out(AREA, Point::new(195.0, 1000.0), 10.0, 0.0, 16.0, 1.0);
        assert_eq!(both.viewport, Rect::new(0.0, 0.0, 190.0, 90.0));
        assert_eq!(both.horizontal, Some(Rect::new(0.0, 90.0, 190.0, 10.0)));
        let fits = lay_out(AREA, Point::new(200.0, 100.0), 10.0, 0.0, 16.0, 1.0);
        assert_eq!((fits.vertical, fits.horizontal), (None, None));
    }

    #[test]
    fn test_a_bar_with_room_past_the_edge_runs_there_and_leaves_the_viewport_whole() {
        let padded = lay_out(AREA, Point::new(150.0, 1000.0), 10.0, 16.0, 16.0, 1.0);
        assert_eq!(padded.viewport, Rect::new(0.0, 0.0, 200.0, 100.0));
        assert_eq!(padded.vertical, Some(Rect::new(206.0, 0.0, 10.0, 100.0)));
        // Room for half the track takes the other half from the viewport.
        let short = lay_out(AREA, Point::new(150.0, 1000.0), 10.0, 5.0, 16.0, 1.0);
        assert_eq!(short.viewport.width, 195.0);
        assert_eq!(short.vertical, Some(Rect::new(195.0, 0.0, 10.0, 100.0)));
    }

    #[test]
    fn test_keys_scroll_only_while_focused_and_stop_at_the_ends() {
        let mut window = still(400, 300);
        let mut view = view(&window);
        assert_eq!(
            window.feed(&mut view, &key("j")),
            ScrollViewResponse::Ignored
        );
        view.set_focused(true);
        assert_eq!(
            window.feed(&mut view, &key("j")),
            ScrollViewResponse::Scrolled
        );
        assert!(window.take_redraw());
        draw(&mut view, &window);
        let line = window.frame().cell_metrics().height;
        assert_eq!(view.offset(), Point::new(0.0, line.round()));
        assert_eq!(
            window.feed(&mut view, &key("G")),
            ScrollViewResponse::Scrolled
        );
        draw(&mut view, &window);
        assert_eq!(view.offset().y, 900.0, "the content's end at the bottom");
        assert_eq!(
            window.feed(&mut view, &key("<pagedown>")),
            ScrollViewResponse::Ignored,
            "already at the end, so an outer view may scroll"
        );
        assert_eq!(
            window.feed(&mut view, &key("<home>")),
            ScrollViewResponse::Scrolled
        );
        draw(&mut view, &window);
        assert_eq!(view.offset().y, 0.0);
        window.feed(&mut view, &key("G"));
        assert_eq!(
            window.feed(&mut view, &key("g")),
            ScrollViewResponse::Handled
        );
        window.feed(&mut view, &key("j"));
        window.feed(&mut view, &key("g"));
        draw(&mut view, &window);
        assert!(view.offset().y > 0.0, "another key between cancels `g`");
        assert_eq!(
            window.feed(&mut view, &key("g")),
            ScrollViewResponse::Scrolled
        );
        draw(&mut view, &window);
        assert_eq!(view.offset().y, 0.0, "`g g` goes to the top");
    }

    #[test]
    fn test_the_wheel_scrolls_lines_or_pixels_and_shift_turns_it_sideways() {
        let mut window = still(400, 300);
        let mut view = view(&window);
        view.set_content_size(1000.0, 1000.0);
        draw(&mut view, &window);
        let inside = Point::new(50.0, 50.0);
        let pixels = WheelInput::new(WheelDelta::Pixels(Point::new(0.0, -30.0)), inside);
        window.feed(&mut view, &Input::Wheel(pixels));
        draw(&mut view, &window);
        assert_eq!(view.offset(), Point::new(0.0, 30.0));
        let notch = WheelDelta::Lines(Point::new(0.0, -1.0));
        let shifted = WheelInput::new(notch, inside).with_mods(Mods::SHIFT);
        window.feed(&mut view, &Input::Wheel(shifted));
        draw(&mut view, &window);
        let line = window.frame().cell_metrics().height;
        assert_eq!(
            view.offset(),
            Point::new((wheel_lines() * line).round(), 30.0)
        );
        let outside = WheelInput::new(notch, Point::new(300.0, 50.0));
        assert_eq!(
            window.feed(&mut view, &Input::Wheel(outside)),
            ScrollViewResponse::Ignored
        );
    }

    #[test]
    fn test_dragging_the_thumb_scrolls_in_proportion_and_a_track_press_jumps_there() {
        let mut window = still(400, 300);
        let mut view = view(&window);
        let track = view
            .layout
            .and_then(|layout| layout.vertical)
            .expect("a bar");
        let thumb = view.bar_y.thumb().expect("a thumb");
        let x = track.x + track.width / 2.0;
        let grab = Point::new(x, thumb.y + 2.0);
        let press = ButtonInput::press(PointerButton::Left, grab);
        assert_eq!(
            window.feed(&mut view, &Input::PointerButton(press)),
            ScrollViewResponse::Handled
        );
        let room = track.height - thumb.height;
        let halfway = Point::new(x, grab.y + room / 2.0);
        assert_eq!(
            window.feed(&mut view, &Input::PointerMoved(halfway)),
            ScrollViewResponse::Scrolled
        );
        assert_eq!(view.offset().y, 450.0, "half of the 900 it can scroll");
        let release = ButtonInput::release(PointerButton::Left, halfway);
        window.feed(&mut view, &Input::PointerButton(release));
        draw(&mut view, &window);
        let below = Point::new(x, track.y + track.height - 1.0);
        let page = ButtonInput::press(PointerButton::Left, below);
        assert_eq!(
            window.feed(&mut view, &Input::PointerButton(page)),
            ScrollViewResponse::Scrolled
        );
        draw(&mut view, &window);
        assert_eq!(view.offset().y, 900.0, "the thumb's middle at the bottom");
    }

    #[test]
    fn test_reveal_scrolls_the_least_that_shows_the_rect() {
        let window = still(400, 300);
        let mut view = view(&window);
        view.reveal(Rect::new(0.0, 150.0, 10.0, 20.0));
        draw(&mut view, &window);
        assert_eq!(view.offset().y, 70.0, "its bottom at the viewport's");
        view.reveal(Rect::new(0.0, 100.0, 10.0, 20.0));
        draw(&mut view, &window);
        assert_eq!(view.offset().y, 70.0, "already in sight");
        view.reveal(Rect::new(0.0, 20.0, 10.0, 20.0));
        draw(&mut view, &window);
        assert_eq!(view.offset().y, 20.0, "its top at the viewport's");
    }

    #[test]
    fn test_a_shrunk_content_pulls_the_offset_back_inside() {
        let window = still(400, 300);
        let mut view = view(&window);
        view.scroll_to(Point::new(0.0, 800.0));
        view.set_content_size(150.0, 300.0);
        draw(&mut view, &window);
        assert_eq!(view.offset().y, 200.0);
    }

    #[test]
    fn test_a_key_glides_there_and_asks_for_frames_until_it_lands() {
        let mut window = TestWindow::keyboard_first(400, 300);
        let mut view = view(&window);
        view.set_focused(true);
        window.feed(&mut view, &key("<pagedown>"));
        let start = Instant::now();
        let mut frame = window.frame();
        view.draw_at(&mut frame, AREA, &Theme::dark(), start);
        let target = view.scroll_y.target();
        assert!(view.offset().y < target, "on the way");
        assert!(view.about_to_wait(&mut window.cx()).is_some());
        let later = start + Duration::from_secs(1);
        view.draw_at(&mut frame, AREA, &Theme::dark(), later);
        assert_eq!(view.offset().y, target);
        assert_eq!(view.about_to_wait(&mut window.cx()), None);
    }

    #[test]
    fn test_the_view_tells_screen_readers_how_far_it_is_scrolled() {
        let window = still(400, 300);
        let mut view = view(&window);
        view.scroll_to(Point::new(0.0, 40.0));
        let mut frame = window.frame();
        view.draw(&mut frame, AREA, &Theme::dark());
        let id = FocusId::new("scroll");
        view.access(&mut frame, id);
        assert_eq!(ui_text(&frame, "t"), "Window \"t\" focused\n  ScrollView\n");
        let tree = crate::testing::access_tree(&frame, "t");
        let node = crate::testing::access_node(&tree, id).expect("described");
        assert_eq!(
            (node.scroll_y(), node.scroll_y_max()),
            (Some(40.0), Some(900.0))
        );
    }

    #[test]
    fn test_an_auto_scrollbar_shows_after_a_scroll_and_fades_out() {
        let theme = Theme {
            scrollbar_show: ScrollbarShow::Auto,
            ..Theme::dark()
        };
        let window = still(400, 300);
        let mut view = view(&window);
        let render = |view: &mut ScrollView, now: Instant| {
            offscreen::render(400, 300, |frame| {
                frame.clear(Rgba::from(theme.background));
                view.draw_at(frame, AREA, &theme, now);
            })
        };
        let Some(rest) = render(&mut view, clock::now()) else {
            return;
        };
        let thumb = view.bar_y.thumb().expect("a thumb");
        // The thumb's last column, two in from the track's edge.
        let at = (thumb.x + thumb.width - 3.0, thumb.y + 4.0);
        rest.assert_pixel(at.0, at.1, theme.background, "hidden before any scroll");
        view.scroll_to(Point::new(0.0, 40.0));
        let scrolled = clock::now();
        let shown = render(&mut view, scrolled).expect("rendered");
        let thumb = view.bar_y.thumb().expect("a thumb");
        // The thumb's last column, two in from the track's edge.
        let at = (thumb.x + thumb.width - 3.0, thumb.y + 4.0);
        shown.assert_pixel(at.0, at.1, theme.scrollbar, "shown after a scroll");
        let later =
            render(&mut view, scrolled + std::time::Duration::from_secs(3)).expect("rendered");
        later.assert_pixel(at.0, at.1, theme.background, "faded out");
    }

    #[test]
    fn test_an_auto_scrollbar_shows_while_pointed_at_or_focused_then_fades() {
        let theme = Theme {
            scrollbar_show: ScrollbarShow::Auto,
            ..Theme::dark()
        };
        let mut window = still(400, 300);
        let mut view = view(&window);
        let start = clock::now();
        let opacity = |view: &mut ScrollView, window: &TestWindow, at: Instant| {
            view.draw_at(&mut window.frame(), AREA, &theme, at);
            view.bar_y.opacity(ScrollbarShow::Auto, at)
        };
        let long = Duration::from_secs(9);
        assert_eq!(opacity(&mut view, &window, start), 0.0, "hidden at rest");
        // Over the content, nowhere near the bar.
        let over = Input::PointerMoved(Point::new(AREA.x + 5.0, AREA.y + 5.0));
        view.handle(&over, &mut window.cx());
        assert_eq!(opacity(&mut view, &window, start), 1.0, "pointed at");
        assert_eq!(opacity(&mut view, &window, start + long), 1.0, "it stays");
        view.handle(&Input::PointerLeft, &mut window.cx());
        let left = start + long;
        assert_eq!(opacity(&mut view, &window, left), 1.0, "a moment more");
        assert_eq!(opacity(&mut view, &window, left + long), 0.0, "faded");
        view.set_focused(true);
        let focused = left + long;
        assert_eq!(opacity(&mut view, &window, focused), 1.0, "focused");
    }

    #[test]
    fn test_the_thumb_is_drawn_in_the_border_color_and_lit_under_the_pointer() {
        let theme = Theme::dark();
        let mut window = still(400, 300);
        let mut view = view(&window);
        let Some(snapshot) = offscreen::render(400, 300, |frame| {
            frame.clear(Rgba::from(theme.background));
            view.draw(frame, AREA, &theme);
        }) else {
            return;
        };
        let thumb = view.bar_y.thumb().expect("a thumb");
        // The thumb's last column, two in from the track's edge.
        let right = thumb.x + thumb.width - 3.0;
        snapshot.assert_pixel(right, thumb.y + 4.0, theme.scrollbar, "resting thumb");
        snapshot.assert_pixel(
            thumb.x + thumb.width - 1.0,
            thumb.y + 4.0,
            theme.background,
            "clear of the edge",
        );
        snapshot.assert_pixel(
            thumb.x,
            thumb.y + 4.0,
            theme.background,
            "a thin thumb at rest",
        );
        window.feed(
            &mut view,
            &Input::PointerMoved(Point::new(right, thumb.y + 4.0)),
        );
        let Some(lit) = offscreen::render(400, 300, |frame| {
            frame.clear(Rgba::from(theme.background));
            view.draw(frame, AREA, &theme);
        }) else {
            return;
        };
        lit.assert_pixel(right, thumb.y + 4.0, theme.muted, "lit thumb");
        let track = theme
            .look(
                crate::Role::Quiet,
                crate::Interaction {
                    hover: 1.0,
                    ..Default::default()
                },
                1.0,
            )
            .over(theme.background);
        let edge = thumb.x + thumb.width - 1.0;
        lit.assert_pixel(edge, thumb.y + 4.0, track, "the lane lit beside the thumb");
        lit.assert_pixel(thumb.x, thumb.y + 4.0, track, "on both sides");
    }
}
