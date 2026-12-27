//! Touch as the pointer and wheel [`Input`]s widgets already take: a tap
//! clicks, a finger held then lifted right clicks, a finger moved scrolls
//! what is under it (or drags it, where it is there to be dragged or the
//! finger was held first), and two fingers pinched zoom.

use std::time::{Duration, Instant};

use super::super::base::geometry::Point;
use super::super::base::key::Mods;
use super::click::double_click_time;
use super::event::{ButtonInput, Input, PointerButton, WheelDelta, WheelInput};

// ========================================================================
// Constants
// ========================================================================

/// How far apart, in logical pixels, two taps of a double tap may be: a
/// finger lands less exactly than a pointer.
const DOUBLE_TAP_SLOP: f32 = 24.0;

/// How long a finger rests before it stands for the right button, or drags
/// where it would scroll.
const HOLD_TIME: Duration = Duration::from_millis(500);

/// How far, in logical pixels, a finger strays and still taps.
const TAP_SLOP: f32 = 8.0;

/// How much further apart, or nearer, two fingers move for each notch of
/// the wheel their pinch makes: a viewport's zoom a notch, so what is
/// zoomed keeps up with the fingers.
const PINCH_NOTCH: f32 = 1.25;

// ========================================================================
// Data Structures
// ========================================================================

/// What a finger did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TouchPhase {
    /// The system took the touch over; it means nothing more.
    Cancelled,
    /// The finger was lifted.
    Ended,
    /// The finger moved.
    Moved,
    /// The finger touched the window.
    Started,
}

/// One change of one finger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Touch {
    /// Whether what is under a finger that `Started` is there to be
    /// dragged, rather than scrolled past.
    pub(crate) drags: bool,
    /// The finger, the same from its start to its end.
    pub(crate) id: u64,
    /// The modifiers held.
    pub(crate) mods: Mods,
    /// What it did.
    pub(crate) phase: TouchPhase,
    /// Where it is, in physical pixels.
    pub(crate) position: Point,
    /// How many physical pixels a logical one takes.
    pub(crate) scale_factor: f64,
}

/// The fingers on one window, and what they are doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Gestures {
    /// What is under way, or `None` with no finger followed.
    current: Option<Gesture>,
    /// When and where the last tap was.
    last_tap: Option<(Instant, Point)>,
    /// How far a touchpad's pinch has zoomed since its last notch, as the
    /// logarithm of the ratio.
    pinched: f32,
}

/// What the fingers on a window are doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    /// A finger holds the left button.
    Drag(Finger),
    /// Two fingers pinch.
    Pinch(Pinch),
    /// A finger is down and has not said yet what it does.
    Rest(Rest),
    /// A finger scrolls.
    Scroll(Scroll),
}

/// One finger, where it was last.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Finger {
    /// Its id.
    id: u64,
    /// Where it is.
    position: Point,
}

/// Two fingers zooming.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pinch {
    /// The point between them as the second landed, which the zoom is
    /// around.
    center: Point,
    /// The finger that landed first.
    first: Finger,
    /// The finger that landed second.
    second: Finger,
    /// How far apart they were at the last notch.
    spread: f32,
}

/// A finger that is down and has not moved.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rest {
    /// Whether what is under it is there to be dragged.
    drags: bool,
    /// The finger, where it landed.
    finger: Finger,
    /// When it landed.
    since: Instant,
}

/// A finger scrolling.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scroll {
    /// The finger.
    finger: Finger,
    /// Where it landed: what is there scrolls, wherever the finger goes.
    start: Point,
}

// ========================================================================
// Gestures Implementations
// ========================================================================

impl Gestures {
    /// Whether a finger is being followed.
    pub(crate) fn is_touching(&self) -> bool {
        self.current.is_some()
    }

    /// Stops following the fingers, for a window whose touches ended
    /// without saying so.
    pub(crate) fn forget(&mut self) {
        self.current = None;
    }

    /// A touchpad's pinch grew what is under the pointer by `delta` of its
    /// size (shrank it when negative): the wheel notch it makes, 1 for in
    /// and -1 for out, once it is worth one.
    pub(crate) fn magnify(&mut self, delta: f32) -> Option<f32> {
        // The system may send no number, or a size gone altogether.
        if delta.is_nan() || delta <= -1.0 {
            return None;
        }
        self.pinched += delta.ln_1p();
        let notch = PINCH_NOTCH.ln();
        if self.pinched.abs() < notch {
            return None;
        }
        let way = self.pinched.signum();
        self.pinched -= way * notch;
        Some(way)
    }

    /// The inputs `touch`, at `now`, makes, in order.
    pub(crate) fn follow(&mut self, touch: Touch, now: Instant) -> Vec<Input> {
        match touch.phase {
            TouchPhase::Started => self.start(touch, now),
            TouchPhase::Moved => self.shift(touch, now),
            TouchPhase::Cancelled | TouchPhase::Ended => self.end(touch, now),
        }
    }

    /// A finger landed: it rests, or pinches with the one down already.
    fn start(&mut self, touch: Touch, now: Instant) -> Vec<Input> {
        let finger = Finger {
            id: touch.id,
            position: touch.position,
        };
        let first = match self.current {
            None => None,
            Some(Gesture::Rest(rest)) => Some(rest.finger),
            Some(Gesture::Scroll(scroll)) => Some(scroll.finger),
            // A finger more while dragging or pinching says nothing.
            Some(Gesture::Drag(_) | Gesture::Pinch(_)) => return Vec::new(),
        };
        let Some(first) = first.filter(|first| first.id != touch.id) else {
            self.current = Some(Gesture::Rest(Rest {
                drags: touch.drags,
                finger,
                since: now,
            }));
            return vec![Input::PointerMoved(touch.position)];
        };
        let center = Point::new(
            (first.position.x + finger.position.x) / 2.0,
            (first.position.y + finger.position.y) / 2.0,
        );
        self.current = Some(Gesture::Pinch(Pinch {
            center,
            first,
            second: finger,
            spread: distance(first.position, finger.position),
        }));
        vec![Input::PointerMoved(center)]
    }

    /// A finger moved: it starts to scroll or drag once past the slop of a
    /// tap, and goes on with what it does.
    fn shift(&mut self, touch: Touch, now: Instant) -> Vec<Input> {
        let to = touch.position;
        match &mut self.current {
            Some(Gesture::Rest(rest)) if rest.finger.id == touch.id => {
                let start = rest.finger.position;
                if distance(start, to) <= TAP_SLOP * touch.scale_factor as f32 {
                    return Vec::new();
                }
                let finger = Finger {
                    position: to,
                    ..rest.finger
                };
                if rest.drags || is_held(rest, now) {
                    self.current = Some(Gesture::Drag(finger));
                    return vec![
                        button(PointerButton::Left, true, start, touch.mods),
                        Input::PointerMoved(to),
                    ];
                }
                self.current = Some(Gesture::Scroll(Scroll { finger, start }));
                vec![wheel(start, to, start, touch.mods)]
            }
            Some(Gesture::Drag(finger)) if finger.id == touch.id => {
                finger.position = to;
                vec![Input::PointerMoved(to)]
            }
            Some(Gesture::Scroll(scroll)) if scroll.finger.id == touch.id => {
                let from = scroll.finger.position;
                scroll.finger.position = to;
                vec![wheel(from, to, scroll.start, touch.mods)]
            }
            Some(Gesture::Pinch(pinch)) => pinch.shift(touch),
            None | Some(Gesture::Rest(_) | Gesture::Drag(_) | Gesture::Scroll(_)) => Vec::new(),
        }
    }

    /// A finger was lifted or its touch taken over: a rest was a tap or a
    /// hold, a drag lets go, and the finger left of a pinch scrolls on.
    fn end(&mut self, touch: Touch, now: Instant) -> Vec<Input> {
        let mut inputs = match self.current {
            Some(Gesture::Rest(rest)) if rest.finger.id == touch.id => {
                match (touch.phase, is_held(&rest, now)) {
                    (TouchPhase::Cancelled, _) => Vec::new(),
                    (_, true) => click(PointerButton::Right, rest.finger.position, touch.mods),
                    (_, false) => {
                        let at = self.tap_at(rest.finger.position, now, touch.scale_factor);
                        click(PointerButton::Left, at, touch.mods)
                    }
                }
            }
            Some(Gesture::Drag(finger)) if finger.id == touch.id => {
                // A touch taken over ends where the finger was last seen.
                let at = match touch.phase {
                    TouchPhase::Cancelled => finger.position,
                    _ => touch.position,
                };
                vec![button(PointerButton::Left, false, at, touch.mods)]
            }
            Some(Gesture::Scroll(scroll)) if scroll.finger.id == touch.id => Vec::new(),
            Some(Gesture::Pinch(pinch)) => {
                let Some(finger) = pinch.other(touch.id) else {
                    return Vec::new();
                };
                self.current = Some(Gesture::Scroll(Scroll {
                    finger,
                    start: pinch.center,
                }));
                return Vec::new();
            }
            None | Some(Gesture::Rest(_) | Gesture::Drag(_) | Gesture::Scroll(_)) => {
                return Vec::new();
            }
        };
        self.current = None;
        // No pointer stays behind a finger, to light what it touched.
        inputs.push(Input::PointerLeft);
        inputs
    }

    /// Where a tap at `point` clicks: on the tap before, when it makes a
    /// double tap with it.
    fn tap_at(&mut self, point: Point, now: Instant, scale_factor: f64) -> Point {
        let slop = DOUBLE_TAP_SLOP * scale_factor as f32;
        let at = self
            .last_tap
            .filter(|(at, last)| {
                now.saturating_duration_since(*at) <= double_click_time()
                    && distance(*last, point) <= slop
            })
            .map_or(point, |(_, last)| last);
        self.last_tap = Some((now, at));
        at
    }
}

// ========================================================================
// Pinch Implementations
// ========================================================================

impl Pinch {
    /// The other finger than `id`, or `None` when `id` is neither.
    fn other(&self, id: u64) -> Option<Finger> {
        match (self.first.id == id, self.second.id == id) {
            (true, _) => Some(self.second),
            (_, true) => Some(self.first),
            (false, false) => None,
        }
    }

    /// A finger moved: a Ctrl (Cmd on macOS) and wheel notch for each step
    /// the two came apart or together since the last.
    fn shift(&mut self, touch: Touch) -> Vec<Input> {
        let finger = match touch.id {
            id if id == self.first.id => &mut self.first,
            id if id == self.second.id => &mut self.second,
            _ => return Vec::new(),
        };
        finger.position = touch.position;
        // Fingers no nearer than a tap's slop, so the ratio stays sane.
        let least = TAP_SLOP * touch.scale_factor as f32;
        let from = self.spread.max(least);
        let to = distance(self.first.position, self.second.position).max(least);
        let notches = ((to / from).ln() / PINCH_NOTCH.ln()).trunc();
        if notches == 0.0 {
            return Vec::new();
        }
        self.spread = from * PINCH_NOTCH.powf(notches);
        let notch = Input::Wheel(WheelInput {
            delta: WheelDelta::Lines(Point::new(0.0, notches.signum())),
            mods: touch.mods | Mods::PRIMARY,
            position: self.center,
        });
        // One notch an input, as a wheel turns: some widgets step by input.
        vec![notch; notches.abs() as usize]
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `button` going down (`pressed`) or up at `position`.
fn button(button: PointerButton, pressed: bool, position: Point, mods: Mods) -> Input {
    Input::PointerButton(ButtonInput {
        button,
        mods,
        position,
        pressed,
    })
}

/// A click of `which` at `position`.
fn click(which: PointerButton, position: Point, mods: Mods) -> Vec<Input> {
    [true, false]
        .map(|pressed| button(which, pressed, position, mods))
        .to_vec()
}

/// How far `a` is from `b`.
fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// Whether `rest` has lasted long enough at `now` to be a hold.
fn is_held(rest: &Rest, now: Instant) -> bool {
    now.saturating_duration_since(rest.since) >= HOLD_TIME
}

/// A scroll by a finger moved from `from` to `to`, of what is at `start`.
fn wheel(from: Point, to: Point, start: Point, mods: Mods) -> Input {
    Input::Wheel(WheelInput {
        delta: WheelDelta::Pixels(Point::new(to.x - from.x, to.y - from.y)),
        mods,
        position: start,
    })
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// A window touched, and the time.
    struct Hand {
        drags: bool,
        gestures: Gestures,
        now: Instant,
    }

    impl Hand {
        fn new() -> Self {
            Self {
                drags: false,
                gestures: Gestures::default(),
                now: Instant::now(),
            }
        }

        fn wait(&mut self, millis: u64) {
            self.now += Duration::from_millis(millis);
        }

        fn touch(&mut self, id: u64, phase: TouchPhase, x: f32, y: f32) -> Vec<Input> {
            let touch = Touch {
                drags: self.drags,
                id,
                mods: Mods::NONE,
                phase,
                position: Point::new(x, y),
                scale_factor: 1.0,
            };
            self.gestures.follow(touch, self.now)
        }
    }

    fn left(pressed: bool, x: f32, y: f32) -> Input {
        button(PointerButton::Left, pressed, Point::new(x, y), Mods::NONE)
    }

    fn scrolled(x: f32, y: f32, start: Point) -> Input {
        wheel(Point::new(0.0, 0.0), Point::new(x, y), start, Mods::NONE)
    }

    #[test]
    fn test_a_tap_clicks_where_it_landed_and_leaves_no_pointer() {
        let mut hand = Hand::new();
        assert_eq!(
            hand.touch(1, TouchPhase::Started, 10.0, 20.0),
            [Input::PointerMoved(Point::new(10.0, 20.0))],
            "no press before it is known to be a tap"
        );
        assert!(hand.touch(1, TouchPhase::Moved, 13.0, 22.0).is_empty());
        assert_eq!(
            hand.touch(1, TouchPhase::Ended, 13.0, 22.0),
            [
                left(true, 10.0, 20.0),
                left(false, 10.0, 20.0),
                Input::PointerLeft
            ]
        );
        assert!(!hand.gestures.is_touching());
        // A second tap a finger's width off lands on the first, to count as
        // a double click; one long after does not.
        hand.wait(200);
        hand.touch(2, TouchPhase::Started, 25.0, 30.0);
        let second = hand.touch(2, TouchPhase::Ended, 25.0, 30.0);
        assert_eq!(second[0], left(true, 10.0, 20.0));
        hand.wait(2_000);
        hand.touch(3, TouchPhase::Started, 25.0, 30.0);
        let later = hand.touch(3, TouchPhase::Ended, 25.0, 30.0);
        assert_eq!(later[0], left(true, 25.0, 30.0));
    }

    #[test]
    fn test_a_finger_moved_scrolls_what_it_landed_on_and_never_presses() {
        let mut hand = Hand::new();
        let start = Point::new(50.0, 100.0);
        hand.touch(1, TouchPhase::Started, start.x, start.y);
        assert_eq!(
            hand.touch(1, TouchPhase::Moved, 50.0, 70.0),
            [scrolled(0.0, -30.0, start)],
            "the content goes with the finger, the slop included"
        );
        hand.wait(1_000);
        assert_eq!(
            hand.touch(1, TouchPhase::Moved, 45.0, 75.0),
            [scrolled(-5.0, 5.0, start)]
        );
        assert_eq!(
            hand.touch(1, TouchPhase::Ended, 45.0, 75.0),
            [Input::PointerLeft]
        );
    }

    #[test]
    fn test_a_finger_on_something_to_drag_or_held_first_drags() {
        let dragged = [
            left(true, 5.0, 5.0),
            Input::PointerMoved(Point::new(40.0, 5.0)),
        ];
        let mut on_handle = Hand::new();
        on_handle.drags = true;
        on_handle.touch(1, TouchPhase::Started, 5.0, 5.0);
        assert_eq!(on_handle.touch(1, TouchPhase::Moved, 40.0, 5.0), dragged);
        assert_eq!(
            on_handle.touch(1, TouchPhase::Cancelled, 0.0, 0.0),
            [left(false, 40.0, 5.0), Input::PointerLeft],
            "taken over, it lets go where it was"
        );
        let mut held = Hand::new();
        held.touch(1, TouchPhase::Started, 5.0, 5.0);
        held.wait(600);
        assert_eq!(held.touch(1, TouchPhase::Moved, 40.0, 5.0), dragged);
        assert_eq!(
            held.touch(1, TouchPhase::Ended, 41.0, 5.0),
            [left(false, 41.0, 5.0), Input::PointerLeft]
        );
    }

    #[test]
    fn test_a_finger_held_and_lifted_right_clicks() {
        let mut hand = Hand::new();
        hand.touch(1, TouchPhase::Started, 5.0, 5.0);
        hand.wait(600);
        let at = Point::new(5.0, 5.0);
        let mut expected = click(PointerButton::Right, at, Mods::NONE);
        expected.push(Input::PointerLeft);
        assert_eq!(hand.touch(1, TouchPhase::Ended, 5.0, 5.0), expected);
        hand.touch(1, TouchPhase::Started, 5.0, 5.0);
        assert_eq!(
            hand.touch(1, TouchPhase::Cancelled, 5.0, 5.0),
            [Input::PointerLeft],
            "a touch taken over is no tap"
        );
    }

    #[test]
    fn test_a_touchpad_s_pinch_adds_up_to_notches() {
        let mut gestures = Gestures::default();
        assert_eq!(gestures.magnify(0.15), None);
        assert_eq!(gestures.magnify(0.15), Some(1.0));
        assert_eq!(gestures.magnify(f32::NAN), None);
        assert_eq!(gestures.magnify(-0.15), None);
        assert_eq!(gestures.magnify(-0.2), Some(-1.0));
    }

    #[test]
    fn test_a_pinch_zooms_a_notch_at_a_time_and_the_finger_left_scrolls() {
        let mut hand = Hand::new();
        hand.touch(1, TouchPhase::Started, 100.0, 50.0);
        let center = Point::new(150.0, 50.0);
        assert_eq!(
            hand.touch(2, TouchPhase::Started, 200.0, 50.0),
            [Input::PointerMoved(center)]
        );
        let notch = |up: f32| {
            Input::Wheel(WheelInput {
                delta: WheelDelta::Lines(Point::new(0.0, up)),
                mods: Mods::PRIMARY,
                position: center,
            })
        };
        // From 100 apart: 120 is short of a notch, 160 is two past it.
        assert!(hand.touch(2, TouchPhase::Moved, 220.0, 50.0).is_empty());
        assert_eq!(
            hand.touch(2, TouchPhase::Moved, 260.0, 50.0),
            [notch(1.0), notch(1.0)]
        );
        assert_eq!(hand.touch(1, TouchPhase::Moved, 140.0, 50.0), [notch(-1.0)]);
        assert!(hand.touch(1, TouchPhase::Ended, 140.0, 50.0).is_empty());
        assert_eq!(
            hand.touch(2, TouchPhase::Moved, 260.0, 60.0),
            [scrolled(0.0, 10.0, center)]
        );
    }
}
