//! The spinner busy work wears: braille dots circling their cell, turned
//! one frame each [`FRAME`], every spinner counted from the same epoch
//! turning in step. Things left running while their owner waits wear their
//! count over a bar gliding to and fro under it instead ([`glide_at`]),
//! moved on the same frames.

use std::time::{Duration, Instant};

// ========================================================================
// Constants
// ========================================================================

/// How long one frame of the spinner shows.
pub const FRAME: Duration = Duration::from_millis(80);

/// How long a running mark's bar takes to glide along its line and back.
pub const GLIDE_PERIOD: Duration = Duration::from_millis(1600);

/// The spinner's frames, three braille dots circling their cell.
const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

// ========================================================================
// Functions
// ========================================================================

/// The glyph a spinner started at `epoch` shows at `now`.
pub fn glyph_at(epoch: Instant, now: Instant) -> char {
    FRAMES[frame_at(now.saturating_duration_since(epoch)) % FRAMES.len()]
}

/// How far along its line, from 0 to 1, a running mark's bar started at
/// `epoch` is at `now`: there in half a period, back in the other half.
pub fn glide_at(epoch: Instant, now: Instant) -> f32 {
    let period = GLIDE_PERIOD.as_secs_f32();
    let elapsed = now.saturating_duration_since(epoch).as_secs_f32();
    let phase = (elapsed % period) / period;
    match phase < 0.5 {
        true => phase * 2.0,
        false => 2.0 - phase * 2.0,
    }
}

/// When a spinner started at `epoch` next turns after `now`.
pub fn next_turn(epoch: Instant, now: Instant) -> Instant {
    let frames = frame_at(now.saturating_duration_since(epoch)) as u32;
    epoch + FRAME * (frames + 1)
}

/// The frame a spinner is on `elapsed` after its epoch, left unwrapped.
fn frame_at(elapsed: Duration) -> usize {
    (elapsed.as_millis() / FRAME.as_millis()) as usize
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
    fn test_a_running_mark_s_bar_glides_along_its_line_and_back() {
        let epoch = Instant::now();
        let half = GLIDE_PERIOD / 2;
        assert_eq!(glide_at(epoch, epoch), 0.0);
        assert_eq!(glide_at(epoch, epoch + half / 2), 0.5);
        assert_eq!(glide_at(epoch, epoch + half), 1.0, "at the far end");
        assert_eq!(
            glide_at(epoch, epoch + half + half / 2),
            0.5,
            "on its way back"
        );
        assert_eq!(
            glide_at(epoch, epoch + GLIDE_PERIOD),
            0.0,
            "home, and round again"
        );
    }

    #[test]
    fn test_the_next_turn_is_the_start_of_the_next_frame() {
        let epoch = Instant::now();
        let mid_second = epoch + FRAME + FRAME / 2;
        assert_eq!(next_turn(epoch, mid_second), epoch + FRAME * 2);
        assert_eq!(next_turn(epoch, epoch), epoch + FRAME);
    }
}
