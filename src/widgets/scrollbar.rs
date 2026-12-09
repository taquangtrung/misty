//! [`Scrollbar`]: one vertical scrollbar drawn as misty's own scroll views
//! draw theirs, for a widget that scrolls itself (a grid of cells, an
//! editor): a thin thumb across the middle of a narrow track down the
//! right edge of what scrolls, a little wider, the track lit, while lit (the pointer over it or dragging its thumb),
//! faded toward the background as far as its opacity says (see
//! [`ScrollbarFade`](crate::ScrollbarFade)).
//!
//! The widget keeps the scroll and the pointer: it says where the track
//! runs ([`Scrollbar::track_at`] puts it against an area's right edge), how
//! much shows of how much there is and how far it is scrolled, in any one
//! unit (rows, pixels), and asks [`Scrollbar::thumb`] where the thumb lies
//! to tell a press on it from one on the track.

use super::super::app::frame::Frame;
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

/// The room on either side of a lit thumb in its lane, in logical pixels,
/// so the thumb never touches a border or the window's edge.
const THUMB_PADDING: f32 = 1.0;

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
    /// How wide a scrollbar's track is, in logical pixels: its lane, the
    /// lit thumb and [`THUMB_PADDING`] on each side. It is all of the bar
    /// there is: what lights under the pointer and what takes it.
    pub const TRACK_WIDTH: f32 = THUMB_WIDTH_LIT + 2.0 * THUMB_PADDING;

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
