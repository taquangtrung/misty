//! [`Scrollbar`]: one vertical scrollbar drawn as misty's own scroll views
//! draw theirs, for a widget that scrolls itself (a grid of cells, an
//! editor): a thin thumb on a quiet track down the right edge of what
//! scrolls, wider while lit (the pointer over it or dragging its thumb),
//! faded toward the background as far as its opacity says (see
//! [`ScrollbarFade`](crate::ScrollbarFade)).
//!
//! The widget keeps the scroll and the pointer: it says where the track
//! runs ([`Scrollbar::track_at`] puts it against an area's right edge), how
//! much shows of how much there is and how far it is scrolled, in any one
//! unit (rows, pixels), and asks [`Scrollbar::thumb`] where the thumb lies
//! to tell a press on it from one on the track.

use super::super::app::frame::Frame;
use super::super::base::color::Rgb;
use super::super::base::geometry::Rect;
use super::super::base::look::{Interaction, Role as LookRole};
use super::super::base::theme::Theme;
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

/// How far a thumb sits in from its track's outer edge, in logical pixels,
/// so it never touches a border or the window's edge.
const THUMB_INSET: f32 = 2.0;

// ========================================================================
// Data Structures
// ========================================================================

/// One vertical scrollbar, as the module documentation describes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrollbar {
    /// How long the content is.
    pub content: f32,
    /// Whether the pointer is over the bar or dragging its thumb: the
    /// track lights and the thumb widens.
    pub lit: bool,
    /// How far the content is scrolled from its start.
    pub offset: f32,
    /// How much of the bar shows, from 0 (nothing is drawn) to 1.
    pub opacity: f32,
    /// The strip the bar runs down, which takes the pointer.
    pub track: Rect,
    /// How much of the content is in sight.
    pub view: f32,
}

// ========================================================================
// Scrollbar Implementations
// ========================================================================

impl Scrollbar {
    /// How wide a scrollbar's track is, the strip that takes the pointer,
    /// in logical pixels.
    pub const TRACK_WIDTH: f32 = 10.0;

    /// The track of a scrollbar down the right edge of `area`, at
    /// `scale_factor`.
    pub fn track_at(area: Rect, scale_factor: f64) -> Rect {
        let width = logical(Self::TRACK_WIDTH, scale_factor).min(area.width);
        Rect::new(area.x + area.width - width, area.y, width, area.height)
    }

    /// Where the thumb lies in the track, at the track's full width, at
    /// `scale_factor`.
    pub fn thumb(&self, scale_factor: f64) -> Rect {
        let min = logical(MIN_THUMB, scale_factor);
        let (start, length) =
            thumb_span(self.track.height, self.view, self.content, self.offset, min);
        Rect::new(self.track.x, self.track.y + start, self.track.width, length)
    }

    /// Draws the bar into `frame` in `theme`'s colors.
    pub fn draw(&self, frame: &mut Frame, theme: &Theme) {
        let thumb = self.thumb(frame.scale_factor());
        draw_bar(
            frame,
            self.track,
            thumb,
            false,
            self.lit,
            self.opacity,
            theme,
        );
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Draws a scrollbar's `track` and its `thumb`, both at the track's full
/// width, along the bottom when `horizontal` and down the right otherwise:
/// the track lit as any quiet part under the pointer while `lit`, the
/// thumb thin at rest and wider while `lit`, [`THUMB_INSET`] in from the
/// track's outer edge, everything faded toward the
/// background as far as `opacity` falls short of 1, and nothing drawn at 0.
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
    let faded = |color: Rgb| color.mix(theme.background, 1.0 - opacity);
    let state = Interaction {
        hover: f32::from(u8::from(lit)) * opacity,
        ..Interaction::default()
    };
    frame.draw_look(track, &theme.look(LookRole::Quiet, state, scale_factor));
    let color = match lit {
        true => faded(theme.scrollbar_hover),
        false => faded(theme.scrollbar),
    };
    let shown = shown_thumb(thumb, horizontal, lit, scale_factor);
    frame.draw_box(shown, &theme.shape.highlight(color, scale_factor));
}

/// The part of `thumb`, at its track's full width, that is drawn: thin at
/// rest and wider while `lit`, [`THUMB_INSET`] in from the track's outer
/// edge (the bottom when `horizontal`, else the right), at `scale_factor`.
fn shown_thumb(thumb: Rect, horizontal: bool, lit: bool, scale_factor: f64) -> Rect {
    let width = match lit {
        true => THUMB_WIDTH_LIT,
        false => THUMB_WIDTH,
    };
    let width = logical(width, scale_factor);
    let inset = logical(THUMB_INSET, scale_factor);
    match horizontal {
        true => Rect::new(
            thumb.x,
            thumb.y + thumb.height - width - inset,
            thumb.width,
            width,
        ),
        false => Rect::new(
            thumb.x + thumb.width - width - inset,
            thumb.y,
            width,
            thumb.height,
        ),
    }
}

/// The shortest a thumb gets at `scale_factor`, in physical pixels.
pub(crate) fn min_thumb(scale_factor: f64) -> f32 {
    logical(MIN_THUMB, scale_factor)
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
    use super::*;

    #[test]
    fn test_the_track_runs_against_the_areas_right_edge() {
        let track = Scrollbar::track_at(Rect::new(0.0, 0.0, 100.0, 50.0), 2.0);
        assert_eq!(
            track,
            Rect::new(80.0, 0.0, 20.0, 50.0),
            "ten logical pixels"
        );
    }

    #[test]
    fn test_the_thumb_is_drawn_clear_of_the_track_s_outer_edge_lit_or_not() {
        let thumb = Rect::new(80.0, 10.0, 20.0, 50.0);
        let resting = shown_thumb(thumb, false, false, 2.0);
        assert_eq!(
            resting,
            Rect::new(86.0, 10.0, 10.0, 50.0),
            "5 wide, 2 in, at twice the scale"
        );
        let lit = shown_thumb(thumb, false, true, 2.0);
        assert_eq!(lit, Rect::new(84.0, 10.0, 12.0, 50.0), "6 wide, as far in");
        let along = shown_thumb(Rect::new(0.0, 80.0, 50.0, 20.0), true, false, 2.0);
        assert_eq!(along.y + along.height, 96.0, "clear of the bottom edge");
    }

    #[test]
    fn test_the_thumb_runs_the_track_as_the_offset_runs_the_content() {
        let bar = |offset| Scrollbar {
            content: 100.0,
            lit: false,
            offset,
            opacity: 1.0,
            track: Rect::new(90.0, 0.0, 10.0, 200.0),
            view: 50.0,
        };
        assert_eq!(bar(0.0).thumb(1.0), Rect::new(90.0, 0.0, 10.0, 100.0));
        assert_eq!(bar(50.0).thumb(1.0).y, 100.0, "at the end");
        let long = Scrollbar {
            content: 1_000_000.0,
            ..bar(0.0)
        };
        assert_eq!(long.thumb(1.0).height, 24.0, "never shorter than grabbable");
    }
}
