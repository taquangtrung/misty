//! The spinner busy work wears: braille dots circling their cell, turned
//! one frame each [`FRAME`], every spinner counted from the same epoch
//! turning in step.

use std::time::{Duration, Instant};

// ========================================================================
// Constants
// ========================================================================

/// How long one frame of the spinner shows.
pub const FRAME: Duration = Duration::from_millis(80);

/// How long one frame of a calm spinner shows: twice a busy one's.
pub const CALM_FRAME: Duration = Duration::from_millis(160);

/// The spinner's frames, three braille dots circling their cell.
pub(crate) const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

// ========================================================================
// Functions
// ========================================================================

/// The glyph a spinner started at `epoch` shows at `now`.
pub fn glyph_at(epoch: Instant, now: Instant) -> char {
    glyph_paced(epoch, now, FRAME)
}

/// The glyph a calm spinner started at `epoch` shows at `now`: turning at
/// half the pace, a frame each [`CALM_FRAME`], for work left running in the
/// background rather than under way.
pub fn calm_glyph_at(epoch: Instant, now: Instant) -> char {
    glyph_paced(epoch, now, CALM_FRAME)
}

/// When a spinner started at `epoch` next turns after `now`.
pub fn next_turn(epoch: Instant, now: Instant) -> Instant {
    next_turn_paced(epoch, now, FRAME)
}

/// When a calm spinner started at `epoch` next turns after `now`.
pub fn next_calm_turn(epoch: Instant, now: Instant) -> Instant {
    next_turn_paced(epoch, now, CALM_FRAME)
}

/// The glyph a spinner turning a frame each `frame` shows at `now`.
fn glyph_paced(epoch: Instant, now: Instant, frame: Duration) -> char {
    FRAMES[frame_at(now.saturating_duration_since(epoch), frame) % FRAMES.len()]
}

/// When a spinner turning a frame each `frame` next turns after `now`.
fn next_turn_paced(epoch: Instant, now: Instant, frame: Duration) -> Instant {
    let frames = frame_at(now.saturating_duration_since(epoch), frame) as u32;
    epoch + frame * (frames + 1)
}

/// The frame a spinner turning each `frame` is on `elapsed` after its
/// epoch, left unwrapped.
fn frame_at(elapsed: Duration, frame: Duration) -> usize {
    (elapsed.as_millis() / frame.as_millis()) as usize
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::HashSet;

    #[test]
    fn test_the_spinner_turns_through_every_frame_and_wraps() {
        let epoch = Instant::now();
        let turn = |step: usize| glyph_at(epoch, epoch + FRAME * step as u32);
        let seen: HashSet<char> = (0..FRAMES.len()).map(turn).collect();
        assert_eq!(seen.len(), FRAMES.len());
        assert_eq!(turn(FRAMES.len()), turn(0));
    }

    #[test]
    fn test_a_calm_spinner_turns_at_half_the_pace() {
        let epoch = Instant::now();
        assert_eq!(calm_glyph_at(epoch, epoch + FRAME), glyph_at(epoch, epoch));
        assert_eq!(
            calm_glyph_at(epoch, epoch + CALM_FRAME),
            glyph_at(epoch, epoch + FRAME)
        );
        assert_eq!(next_calm_turn(epoch, epoch), epoch + CALM_FRAME);
    }

    #[test]
    fn test_the_next_turn_is_the_start_of_the_next_frame() {
        let epoch = Instant::now();
        let mid_second = epoch + FRAME + FRAME / 2;
        assert_eq!(next_turn(epoch, mid_second), epoch + FRAME * 2);
        assert_eq!(next_turn(epoch, epoch), epoch + FRAME);
    }
}
