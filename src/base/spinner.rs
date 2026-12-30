//! The spinner busy work wears: six dots in a ring, a bright one circling
//! it with a tail fading behind, turned one frame each [`FRAME`], every
//! spinner counted from the same epoch turning in step.

use std::time::{Duration, Instant};

// ========================================================================
// Constants
// ========================================================================

/// How long one frame of the spinner shows.
pub const FRAME: Duration = Duration::from_millis(80);

/// How long one frame of a calm spinner shows: twice a busy one's.
pub const CALM_FRAME: Duration = Duration::from_millis(160);

/// The dots of the ring, by column and row, in the order the bright one
/// passes them.
pub(crate) const RING: [(u8, u8); 6] = [(0, 0), (1, 0), (1, 1), (1, 2), (0, 2), (0, 1)];

/// How many frames the bright dot takes from one dot to the next: it is
/// between the two for one, so it glides rather than jumps.
const FRAMES_PER_DOT: usize = 2;

/// How many frames a whole turn takes.
pub(crate) const FRAMES: usize = RING.len() * FRAMES_PER_DOT;

/// How many dots behind the bright one the tail fades out over.
const TAIL: f32 = 4.5;

/// How much of a dot shows past the tail's end, so the ring stays whole.
const REST: f32 = 0.18;

// ========================================================================
// Functions
// ========================================================================

/// The frame a spinner started at `epoch` shows at `now`, under [`FRAMES`].
pub(crate) fn frame_at(epoch: Instant, now: Instant) -> usize {
    turns(epoch, now, FRAME) % FRAMES
}

/// The frame a calm spinner started at `epoch` shows at `now`: turning at
/// half the pace, a frame each [`CALM_FRAME`], for work left running in the
/// background rather than under way.
pub(crate) fn calm_frame_at(epoch: Instant, now: Instant) -> usize {
    turns(epoch, now, CALM_FRAME) % FRAMES
}

/// When a spinner started at `epoch` next turns after `now`. Draw again
/// then, not a [`FRAME`] from now: that drifts, and skips a frame each time
/// it has drifted by one.
pub fn next_turn(epoch: Instant, now: Instant) -> Instant {
    epoch + FRAME * (turns(epoch, now, FRAME) as u32 + 1)
}

/// When a calm spinner started at `epoch` next turns after `now`.
pub fn next_calm_turn(epoch: Instant, now: Instant) -> Instant {
    epoch + CALM_FRAME * (turns(epoch, now, CALM_FRAME) as u32 + 1)
}

/// How much of the dot at `place` in [`RING`] shows in `frame`, from 0
/// (nothing) to 1 (in full): in full where the bright one is, coming up
/// just ahead of it, and fading behind.
pub(crate) fn brightness(frame: usize, place: usize) -> f32 {
    let ring = RING.len() as f32;
    let head = frame as f32 / FRAMES_PER_DOT as f32;
    let behind = (head - place as f32).rem_euclid(ring);
    let ahead = ring - behind;
    match ahead < 1.0 {
        true => 1.0 - ahead / 2.0,
        false => (1.0 - behind / TAIL).max(REST),
    }
}

/// How many times a spinner started at `epoch`, turning each `frame`, has
/// turned by `now`.
fn turns(epoch: Instant, now: Instant, frame: Duration) -> usize {
    (now.saturating_duration_since(epoch).as_millis() / frame.as_millis()) as usize
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_the_spinner_turns_through_every_frame_and_wraps() {
        let epoch = Instant::now();
        let turn = |step: usize| frame_at(epoch, epoch + FRAME * step as u32);
        assert!((0..FRAMES).map(turn).eq(0..FRAMES));
        assert_eq!(turn(FRAMES), turn(0));
    }

    #[test]
    fn test_the_ring_keeps_its_light_and_moves_evenly() {
        // Regression: its frames lit three dots, then four, then three, so
        // it swelled and shrank as it turned.
        let light =
            |frame: usize| -> f32 { (0..RING.len()).map(|place| brightness(frame, place)).sum() };
        let all: Vec<f32> = (0..FRAMES).map(light).collect();
        let (least, most) = all.iter().fold((f32::MAX, 0.0_f32), |(low, high), at| {
            (low.min(*at), high.max(*at))
        });
        assert!(most / least < 1.1, "steady: {all:?}");
        for frame in 0..FRAMES {
            for place in 0..RING.len() {
                let next = brightness(frame + FRAMES_PER_DOT, (place + 1) % RING.len());
                assert!(
                    (brightness(frame, place) - next).abs() < 1e-4,
                    "{frame} {place}"
                );
            }
        }
    }

    #[test]
    fn test_a_calm_spinner_turns_at_half_the_pace() {
        let epoch = Instant::now();
        assert_eq!(calm_frame_at(epoch, epoch + FRAME), 0);
        assert_eq!(calm_frame_at(epoch, epoch + CALM_FRAME), 1);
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
