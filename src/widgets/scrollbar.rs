//! [`Scrollbar`]: misty's scrollbar, for anything that scrolls, its look
//! and its behaviour in one place. Misty's own scroll views hold one along
//! each side they overflow, and a widget that scrolls itself (a grid of
//! cells, an editor) holds one too.
//!
//! It looks the same everywhere: a thin thumb across the middle of a
//! narrow track, a little wider in the theme's `scrollbar_hover`, and the
//! track lit, while the pointer is over it or drags it. Where the theme
//! shows scrollbars only around scrolling ([`ScrollbarShow::Auto`]) it
//! shows when the offset moves and while it is lit or held, then fades out
//! (see [`ScrollbarFade`]).
//!
//! It behaves the same everywhere: a press on the thumb takes hold of it
//! where it was pressed, a press on the track brings the thumb's middle to
//! the pointer and takes hold of it there, and a drag then scrolls, even
//! off the bar, until the button is let go.
//!
//! The app keeps the scroll, in any one unit (rows, pixels). Each frame it
//! tells the bar where its track runs and how far it is scrolled
//! ([`Scrollbar::set`]), offers it the pointer before anything under it
//! ([`Scrollbar::handle`]), applies the offset it answers with, and draws
//! it ([`Scrollbar::draw`]):
//!
//! ```
//! use std::time::Instant;
//!
//! use misty::widgets::{ScrollMetrics, Scrollbar, ScrollbarResponse};
//! use misty::{ButtonInput, Input, Point, PointerButton, Rect};
//!
//! let now = Instant::now();
//! let mut bar = Scrollbar::vertical();
//! let mut offset = 0.0;
//! let track = Scrollbar::track_at(Rect::new(0.0, 0.0, 400.0, 300.0), 1.0);
//! bar.set(track, ScrollMetrics::new(1000.0, 300.0, offset), 1.0, now);
//! // A press on the track below the thumb brings the thumb there.
//! let press = ButtonInput::press(PointerButton::Left, Point::new(396.0, 250.0));
//! if let ScrollbarResponse::ScrollTo(to) = bar.handle(&Input::PointerButton(press), now) {
//!     offset = to;
//! }
//! assert!(offset > 0.0);
//! ```

use std::time::Instant;

use super::super::app::frame::Frame;
use super::super::base::geometry::{Point, Rect};
use super::super::base::look::{Interaction, Role as LookRole};
use super::super::base::scrollbar::{ScrollbarFade, ScrollbarShow};
use super::super::base::theme::Theme;
use super::super::input::event::{Input, PointerButton};
use super::super::render::icon::logical;

// ========================================================================
// Constants
// ========================================================================

/// How wide a resting thumb is, in logical pixels.
const THUMB_WIDTH: f32 = 5.0;

/// How wide a lit thumb is, in logical pixels.
const THUMB_WIDTH_LIT: f32 = 6.0;

/// The shortest a thumb gets, however long the content, in logical pixels.
const MIN_THUMB: f32 = 24.0;

/// The room on either side of a lit thumb in its track, in logical pixels,
/// so the thumb never touches a border or the window's edge.
const THUMB_PADDING: f32 = 1.0;

/// How much of a dimmed bar shows while it is not lit or held.
const DIMMED: f32 = 0.5;

// ========================================================================
// Data Structures
// ========================================================================

/// One scrollbar, as the module documentation describes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrollbar {
    /// Whether it shows at half strength while not lit or held, as an
    /// inactive pane's does.
    dimmed: bool,
    /// When it shows while the theme shows scrollbars only around
    /// scrolling.
    fade: ScrollbarFade,
    /// How far along the thumb the pointer took hold of it, while it drags.
    grab: Option<f32>,
    /// Whether the app holds it in full, as while its view is focused.
    held: bool,
    /// Whether it runs along the bottom, scrolling sideways.
    horizontal: bool,
    /// Whether the pointer is over the track.
    hovered: bool,
    /// Whether the app lights it, as while the keyboard scrolls its view.
    keyed: bool,
    /// What it scrolls, as last set.
    metrics: ScrollMetrics,
    /// The display's scale factor, as last set.
    scale_factor: f64,
    /// Where its track runs, while there is anything to scroll.
    track: Option<Rect>,
}

/// How much a [`Scrollbar`] scrolls, in any one unit (rows, pixels).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollMetrics {
    /// How long the content is.
    pub content: f32,
    /// How far the content is scrolled from its start.
    pub offset: f32,
    /// How much of the content is in sight.
    pub view: f32,
}

/// What became of an input offered to a [`Scrollbar`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ScrollbarResponse {
    /// Its look changed (the pointer came over it or left it): draw again.
    /// The input may still be another's.
    Changed,
    /// The input is not the bar's.
    Ignored,
    /// The bar scrolls to this offset, held inside the content; nothing
    /// else should have the input.
    ScrollTo(f32),
    /// The bar took the input without scrolling (a press on the thumb, the
    /// release ending a drag); nothing else should have it.
    Took,
}

// ========================================================================
// Scrollbar Implementations
// ========================================================================

impl Scrollbar {
    /// How wide a scrollbar's track is, in logical pixels: the lit thumb
    /// and [`THUMB_PADDING`] on each side. It is all of the bar there is:
    /// what lights under the pointer and what takes it.
    pub const TRACK_WIDTH: f32 = THUMB_WIDTH_LIT + 2.0 * THUMB_PADDING;

    // ------------------------------------------------------------------
    // State
    // ------------------------------------------------------------------

    /// A bar down the right, scrolling up and down, with nothing to scroll
    /// yet.
    pub fn vertical() -> Self {
        Self {
            dimmed: false,
            fade: ScrollbarFade::new(),
            grab: None,
            held: false,
            horizontal: false,
            hovered: false,
            keyed: false,
            metrics: ScrollMetrics::default(),
            scale_factor: 1.0,
            track: None,
        }
    }

    /// A bar along the bottom, scrolling sideways, with nothing to scroll
    /// yet.
    pub fn horizontal() -> Self {
        Self {
            horizontal: true,
            ..Self::vertical()
        }
    }

    /// The track of a vertical bar down the right edge of `area`, at
    /// `scale_factor`.
    pub fn track_at(area: Rect, scale_factor: f64) -> Rect {
        let width = logical(Self::TRACK_WIDTH, scale_factor).min(area.width);
        Rect::new(area.x + area.width - width, area.y, width, area.height)
    }

    /// Lays the bar in `track` for `metrics` at `scale_factor`, as of
    /// `now`: shown while the content is longer than the view, and woken
    /// (see [`ScrollbarFade`]) when the offset moved since it was last set.
    pub fn set(&mut self, track: Rect, metrics: ScrollMetrics, scale_factor: f64, now: Instant) {
        if metrics.content <= metrics.view {
            self.clear();
            return;
        }
        if self.track.is_some() && metrics.offset != self.metrics.offset {
            self.fade.wake(now);
        }
        self.track = Some(track);
        self.metrics = metrics;
        self.scale_factor = scale_factor;
    }

    /// Takes the bar away, as when there is nothing to scroll: nothing is
    /// drawn and nothing takes the pointer.
    pub fn clear(&mut self) {
        self.track = None;
        self.grab = None;
        self.hovered = false;
    }

    /// Holds the bar in full (`true`) while the app wants it seen, as while
    /// its view is focused; let go, it shows a moment, then fades.
    pub fn set_held(&mut self, held: bool, now: Instant) {
        self.light(|bar| bar.held = held, now);
    }

    /// Lights the bar as the pointer over it would (`true`), as an app does
    /// while the keyboard scrolls what it shows.
    pub fn set_keyed(&mut self, keyed: bool, now: Instant) {
        self.light(|bar| bar.keyed = keyed, now);
    }

    /// Shows the bar at half strength (`true`) while it is not lit or held,
    /// as an inactive pane's.
    pub fn set_dimmed(&mut self, dimmed: bool) {
        self.dimmed = dimmed;
    }

    // ------------------------------------------------------------------
    // Pointer
    // ------------------------------------------------------------------

    /// Reacts to the pointer `input` at `now`, as the module documentation
    /// says: a left press on the track takes hold of the thumb, a move
    /// drags it, a release lets it go. Offer it every pointer input before
    /// anything under the bar, so a drag keeps it.
    pub fn handle(&mut self, input: &Input, now: Instant) -> ScrollbarResponse {
        match input {
            Input::PointerButton(button) if button.button == PointerButton::Left => {
                match button.pressed {
                    true => self.press(button.position, now),
                    false => match self.grab.take() {
                        Some(_) => {
                            self.hover(button.position, now);
                            ScrollbarResponse::Took
                        }
                        None => ScrollbarResponse::Ignored,
                    },
                }
            }
            Input::PointerMoved(point) => match self.grab {
                Some(grab) => self.drag_to(self.along(*point) - grab),
                None => match self.hover(*point, now) {
                    true => ScrollbarResponse::Changed,
                    false => ScrollbarResponse::Ignored,
                },
            },
            Input::PointerLeft if self.grab.is_none() && self.hovered => {
                self.light(|bar| bar.hovered = false, now);
                ScrollbarResponse::Changed
            }
            Input::FocusLost => {
                self.light(|bar| bar.grab = None, now);
                ScrollbarResponse::Ignored
            }
            _ => ScrollbarResponse::Ignored,
        }
    }

    /// Whether `point` is over the track, while the bar shows.
    pub fn is_over(&self, point: Point) -> bool {
        self.track.is_some_and(|track| track.contains(point))
    }

    /// Whether the thumb is being dragged.
    pub fn is_dragging(&self) -> bool {
        self.grab.is_some()
    }

    /// Whether the bar is lit: the pointer over it or dragging its thumb,
    /// or the app lighting it ([`Self::set_keyed`]).
    pub fn is_lit(&self) -> bool {
        self.hovered || self.grab.is_some() || self.keyed
    }

    // ------------------------------------------------------------------
    // Geometry
    // ------------------------------------------------------------------

    /// Where the track runs, while the bar shows.
    pub fn track(&self) -> Option<Rect> {
        self.track
    }

    /// Where the thumb lies in the track, at the track's full width, while
    /// the bar shows.
    pub fn thumb(&self) -> Option<Rect> {
        let track = self.track?;
        let (start, length) = self.thumb_span(track);
        Some(match self.horizontal {
            true => Rect::new(track.x + start, track.y, length, track.height),
            false => Rect::new(track.x, track.y + start, track.width, length),
        })
    }

    // ------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------

    /// Draws the bar into `frame` in `theme`'s colors as of `now`, shown as
    /// the theme's [`ScrollbarShow`] says; nothing while there is nothing
    /// to scroll.
    pub fn draw(&self, frame: &mut Frame, theme: &Theme, now: Instant) {
        let (Some(track), Some(thumb)) = (self.track, self.thumb()) else {
            return;
        };
        let opacity = self.opacity(theme.scrollbar_show, now);
        draw_bar(
            frame,
            track,
            thumb,
            self.horizontal,
            self.is_lit(),
            opacity,
            theme,
        );
    }

    /// How much of the bar shows at `now`, shown as `show` says: in full
    /// while lit or held unless never shown, else as its fade says; half
    /// that while dimmed.
    pub fn opacity(&self, show: ScrollbarShow, now: Instant) -> f32 {
        let wanted = self.is_lit() || self.held;
        let opacity = match (wanted, show) {
            (true, ScrollbarShow::Auto) => 1.0,
            _ => self.fade.opacity(show, now),
        };
        match self.dimmed && !wanted {
            true => opacity * DIMMED,
            false => opacity,
        }
    }

    /// When the bar's next frame is due at `now`, shown as `show` says,
    /// while it fades; `None` once it is still.
    pub fn next_frame(&self, show: ScrollbarShow, now: Instant) -> Option<Instant> {
        match self.track.is_some() && !self.is_lit() && !self.held {
            true => self.fade.next_frame(show, now),
            false => None,
        }
    }

    // ------------------------------------------------------------------
    // Helpers
    // ------------------------------------------------------------------

    /// Reacts to a left press at `point`: takes hold of the thumb under
    /// it, or brings the thumb's middle to it on the track.
    fn press(&mut self, point: Point, now: Instant) -> ScrollbarResponse {
        let Some(track) = self.track.filter(|track| track.contains(point)) else {
            return ScrollbarResponse::Ignored;
        };
        let (start, length) = self.thumb_span(track);
        let along = self.along(point) - self.span(track).0;
        let on_thumb = (start..=start + length).contains(&along);
        let grab = match on_thumb {
            true => along - start,
            false => length / 2.0,
        };
        self.light(
            |bar| {
                bar.hovered = true;
                bar.grab = Some(grab);
            },
            now,
        );
        match on_thumb {
            true => ScrollbarResponse::Took,
            false => self.drag_to(self.along(point) - grab),
        }
    }

    /// The offset with the thumb's start at `start` along the bar, held
    /// inside the content.
    fn drag_to(&self, start: f32) -> ScrollbarResponse {
        let Some(track) = self.track else {
            return ScrollbarResponse::Ignored;
        };
        let (_, length) = self.thumb_span(track);
        let (track_start, track_length) = self.span(track);
        let travel = track_length - length;
        let share = match travel > 0.0 {
            true => ((start - track_start) / travel).clamp(0.0, 1.0),
            false => 0.0,
        };
        let max = (self.metrics.content - self.metrics.view).max(0.0);
        ScrollbarResponse::ScrollTo(share * max)
    }

    /// Notes whether the pointer at `point` is over the track; says
    /// whether that changed.
    fn hover(&mut self, point: Point, now: Instant) -> bool {
        let hovered = self.is_over(point);
        let changed = hovered != self.hovered;
        self.light(|bar| bar.hovered = hovered, now);
        changed
    }

    /// Changes what lights or holds the bar with `change`, waking it when
    /// that starts or stops, so it shows a moment after before it fades.
    fn light(&mut self, change: impl FnOnce(&mut Self), now: Instant) {
        let before = self.is_lit() || self.held;
        change(self);
        if before != (self.is_lit() || self.held) {
            self.fade.wake(now);
        }
    }

    /// Where the thumb starts along `track`, from the track's start, and
    /// how long it is.
    fn thumb_span(&self, track: Rect) -> (f32, f32) {
        let (_, length) = self.span(track);
        let ScrollMetrics {
            content,
            offset,
            view,
        } = self.metrics;
        thumb_span(
            length,
            view,
            content,
            offset,
            logical(MIN_THUMB, self.scale_factor),
        )
    }

    /// Where `rect` starts along the bar, and how long it is.
    fn span(&self, rect: Rect) -> (f32, f32) {
        match self.horizontal {
            true => (rect.x, rect.width),
            false => (rect.y, rect.height),
        }
    }

    /// The part of `point` along the bar.
    fn along(&self, point: Point) -> f32 {
        match self.horizontal {
            true => point.x,
            false => point.y,
        }
    }
}

impl Default for Scrollbar {
    fn default() -> Self {
        Self::vertical()
    }
}

// ========================================================================
// ScrollMetrics Implementations
// ========================================================================

impl ScrollMetrics {
    /// Content `content` long, `view` of it in sight, scrolled `offset`
    /// from its start.
    pub fn new(content: f32, view: f32, offset: f32) -> Self {
        Self {
            content,
            offset,
            view,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Draws a scrollbar's `thumb` in its `track`, both given at the track's
/// full width, along the bottom when `horizontal` and down the right
/// otherwise: the track lit as any quiet part while `lit`, and the thumb
/// across its middle, thin at rest and a little wider in the hover color
/// while `lit`; everything faded toward the background as far as
/// `opacity` falls short of 1, nothing at 0.
pub(crate) fn draw_bar(
    frame: &mut Frame,
    track: Rect,
    thumb: Rect,
    horizontal: bool,
    lit: bool,
    opacity: f32,
    theme: &Theme,
) {
    if opacity <= 0.0 {
        return;
    }
    let scale_factor = frame.scale_factor();
    if lit {
        let state = Interaction {
            hover: opacity,
            ..Interaction::default()
        };
        frame.draw_look(track, &theme.look(LookRole::Quiet, state, scale_factor));
    }
    let color = match lit {
        true => theme.scrollbar_hover,
        false => theme.scrollbar,
    };
    let color = color.mix(theme.background, 1.0 - opacity);
    let shown = shown_thumb(thumb, horizontal, lit, scale_factor);
    frame.draw_box(shown, &theme.shape.highlight(color, scale_factor));
}

/// The part of `thumb`, given at its track's full width, that is drawn:
/// thin at rest and wider while `lit`, across the middle of the track (on
/// whole pixels at `scale_factor`), so it grows evenly to either side.
fn shown_thumb(thumb: Rect, horizontal: bool, lit: bool, scale_factor: f64) -> Rect {
    let width = match lit {
        true => THUMB_WIDTH_LIT,
        false => THUMB_WIDTH,
    };
    let width = logical(width, scale_factor);
    let across = match horizontal {
        true => thumb.height,
        false => thumb.width,
    };
    // An odd pixel left over goes before the thumb, keeping it off the
    // track's outer edge.
    let before = ((across - width) / 2.0).ceil().max(0.0);
    match horizontal {
        true => Rect::new(thumb.x, thumb.y + before, thumb.width, width),
        false => Rect::new(thumb.x + before, thumb.y, width, thumb.height),
    }
}

/// Where a thumb starts along a track `track` long, and how long it is,
/// for a viewport `view` long onto content `content` long scrolled to
/// `offset`: as long as the share of the content in sight, but at least
/// `min` (and no longer than the track).
pub(crate) fn thumb_span(track: f32, view: f32, content: f32, offset: f32, min: f32) -> (f32, f32) {
    if content <= 0.0 {
        return (0.0, track);
    }
    let length = (track * view / content).max(min).min(track);
    let max = (content - view).max(0.0);
    let share = if max > 0.0 { offset / max } else { 0.0 };
    ((track - length) * share.clamp(0.0, 1.0), length)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::super::input::event::ButtonInput;
    use super::*;

    #[test]
    fn test_the_track_runs_against_the_areas_right_edge() {
        let track = Scrollbar::track_at(Rect::new(0.0, 0.0, 100.0, 50.0), 2.0);
        assert_eq!(
            track,
            Rect::new(84.0, 0.0, 16.0, 50.0),
            "the lit thumb and a pixel each side, at twice the scale"
        );
    }

    #[test]
    fn test_the_thumb_grows_evenly_across_the_middle_of_its_track() {
        // A track of 16 at twice the scale.
        let thumb = Rect::new(84.0, 10.0, 16.0, 50.0);
        let resting = shown_thumb(thumb, false, false, 2.0);
        assert_eq!(
            resting,
            Rect::new(87.0, 10.0, 10.0, 50.0),
            "5 wide, 1.5 each side"
        );
        let lit = shown_thumb(thumb, false, true, 2.0);
        assert_eq!(
            lit,
            Rect::new(86.0, 10.0, 12.0, 50.0),
            "6 wide, 1 each side"
        );
        // At the scale of 1 the odd pixel goes before, off the edge.
        let one = shown_thumb(Rect::new(92.0, 0.0, 8.0, 50.0), false, false, 1.0);
        assert_eq!((one.x, one.width), (94.0, 5.0));
        let along = shown_thumb(Rect::new(0.0, 84.0, 50.0, 16.0), true, true, 2.0);
        assert_eq!(
            (along.y, along.height),
            (86.0, 12.0),
            "the same along the bottom"
        );
    }

    fn now() -> Instant {
        Instant::now()
    }

    /// A bar of 100 rows, 50 shown, scrolled `offset`, down a track 200
    /// tall at the right of a 100 wide area.
    fn bar(offset: f32) -> Scrollbar {
        let mut bar = Scrollbar::vertical();
        let track = Scrollbar::track_at(Rect::new(0.0, 0.0, 100.0, 200.0), 1.0);
        bar.set(track, ScrollMetrics::new(100.0, 50.0, offset), 1.0, now());
        bar
    }

    fn press(y: f32) -> Input {
        Input::PointerButton(ButtonInput::press(PointerButton::Left, Point::new(96.0, y)))
    }

    fn release(y: f32) -> Input {
        Input::PointerButton(ButtonInput::release(
            PointerButton::Left,
            Point::new(96.0, y),
        ))
    }

    #[test]
    fn test_the_thumb_shows_the_share_in_sight_but_never_shrinks_past_its_minimum() {
        assert_eq!(thumb_span(100.0, 100.0, 400.0, 0.0, 10.0), (0.0, 25.0));
        assert_eq!(thumb_span(100.0, 100.0, 400.0, 300.0, 10.0), (75.0, 25.0));
        assert_eq!(thumb_span(100.0, 100.0, 400.0, 150.0, 10.0), (37.5, 25.0));
        assert_eq!(thumb_span(100.0, 10.0, 100_000.0, 0.0, 20.0).1, 20.0);
    }

    #[test]
    fn test_the_thumb_runs_the_track_as_the_offset_runs_the_content() {
        assert_eq!(bar(0.0).thumb(), Some(Rect::new(92.0, 0.0, 8.0, 100.0)));
        assert_eq!(
            bar(50.0).thumb().map(|thumb| thumb.y),
            Some(100.0),
            "at the end"
        );
        let mut long = Scrollbar::vertical();
        long.set(
            Rect::new(92.0, 0.0, 8.0, 200.0),
            ScrollMetrics::new(1_000_000.0, 50.0, 0.0),
            1.0,
            now(),
        );
        let height = long.thumb().map(|thumb| thumb.height);
        assert_eq!(height, Some(24.0), "never shorter than grabbable");
    }

    #[test]
    fn test_a_bar_with_nothing_to_scroll_shows_nothing_and_takes_nothing() {
        let mut bar = Scrollbar::vertical();
        let track = Rect::new(92.0, 0.0, 8.0, 200.0);
        bar.set(track, ScrollMetrics::new(50.0, 50.0, 0.0), 1.0, now());
        assert_eq!(bar.track(), None);
        assert_eq!(bar.handle(&press(10.0), now()), ScrollbarResponse::Ignored);
    }

    #[test]
    fn test_a_drag_holds_the_thumb_where_it_was_taken_even_off_the_bar() {
        let mut bar = bar(0.0);
        // Taken 10 down the thumb, which is 100 long and travels 100.
        assert_eq!(bar.handle(&press(10.0), now()), ScrollbarResponse::Took);
        assert!(bar.is_dragging() && bar.is_lit());
        let moved = Input::PointerMoved(Point::new(20.0, 60.0));
        assert_eq!(
            bar.handle(&moved, now()),
            ScrollbarResponse::ScrollTo(25.0),
            "halfway down, off to the left"
        );
        let past = Input::PointerMoved(Point::new(96.0, 900.0));
        assert_eq!(
            bar.handle(&past, now()),
            ScrollbarResponse::ScrollTo(50.0),
            "held to the end"
        );
        assert_eq!(bar.handle(&release(900.0), now()), ScrollbarResponse::Took);
        assert!(!bar.is_dragging() && !bar.is_lit(), "let go off the bar");
    }

    #[test]
    fn test_a_press_on_the_track_brings_the_thumbs_middle_there_and_holds_it() {
        let mut bar = bar(0.0);
        // The thumb's middle at 150 puts its start at 100, the end.
        assert_eq!(
            bar.handle(&press(150.0), now()),
            ScrollbarResponse::ScrollTo(50.0)
        );
        assert!(bar.is_dragging(), "then drags from its middle");
        let back = Input::PointerMoved(Point::new(96.0, 100.0));
        assert_eq!(bar.handle(&back, now()), ScrollbarResponse::ScrollTo(25.0));
    }

    #[test]
    fn test_the_pointer_lights_the_bar_and_a_leave_shows_it_a_moment() {
        let mut bar = bar(0.0);
        let show = ScrollbarShow::Auto;
        let at = now();
        assert_eq!(bar.opacity(show, at), 0.0, "hidden until wanted");
        let over = Input::PointerMoved(Point::new(96.0, 50.0));
        assert_eq!(bar.handle(&over, at), ScrollbarResponse::Changed);
        assert_eq!(
            bar.handle(&over, at),
            ScrollbarResponse::Ignored,
            "no change"
        );
        assert!(bar.is_lit());
        assert_eq!(bar.opacity(show, at), 1.0);
        assert_eq!(bar.next_frame(show, at), None, "still while lit");
        assert_eq!(
            bar.handle(&Input::PointerLeft, at),
            ScrollbarResponse::Changed
        );
        assert_eq!(bar.opacity(show, at), 1.0, "held a moment");
        assert!(bar.next_frame(show, at).is_some(), "then fades");
    }

    #[test]
    fn test_a_moved_offset_wakes_the_bar_and_dimming_halves_it_until_held() {
        let mut bar = bar(0.0);
        let show = ScrollbarShow::Auto;
        let at = now();
        let track = bar.track().expect("shown");
        bar.set(track, ScrollMetrics::new(100.0, 50.0, 10.0), 1.0, at);
        assert_eq!(bar.opacity(show, at), 1.0, "woken by the scroll");
        bar.set_dimmed(true);
        assert_eq!(bar.opacity(show, at), 0.5);
        bar.set_held(true, at);
        assert_eq!(bar.opacity(show, at), 1.0, "held in full");
        assert_eq!(bar.opacity(ScrollbarShow::Never, at), 0.0, "never shown");
    }

    #[test]
    fn test_a_horizontal_bar_runs_and_drags_sideways() {
        let mut bar = Scrollbar::horizontal();
        let track = Rect::new(0.0, 92.0, 200.0, 8.0);
        bar.set(track, ScrollMetrics::new(100.0, 50.0, 50.0), 1.0, now());
        assert_eq!(bar.thumb(), Some(Rect::new(100.0, 92.0, 100.0, 8.0)));
        let press = ButtonInput::press(PointerButton::Left, Point::new(10.0, 96.0));
        let response = bar.handle(&Input::PointerButton(press), now());
        assert_eq!(
            response,
            ScrollbarResponse::ScrollTo(0.0),
            "the middle to 10 holds it at the start"
        );
    }
}
