//! What a view laid out from right to left does with the pointer and the
//! keys. It is drawn as if from left to right and turned around once it is
//! done ([`Frame::mirrored`]), so every point that comes in is turned around
//! as well, and the Left and Right keys trade places ([`Flip`]). What is not
//! turned around in it, as text, turns them back the same way. [`Lands`]
//! follows where all of this ends up in the window.

use std::borrow::Cow;

use super::super::base::cursor::CursorIcon;
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode};
use super::super::input::event::{ButtonInput, Input, WheelDelta, WheelInput};
use super::frame::Frame;

// ========================================================================
// Data Structures
// ========================================================================

/// How a part of a window that is turned around turns what comes in around
/// too, or not at all for a part that is not. Doing it twice undoes it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Flip {
    /// What [`Rect::mirrored`] takes; `None` for a part drawn as it is.
    ends: Option<f32>,
}

/// Where a part of a window ends up across the window once that part, and
/// those around it, are mirrored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lands {
    /// Whether left and right are the other way around.
    pub(crate) mirrored: bool,
    /// Where the part's zero across is seen.
    origin: f32,
}

// ========================================================================
// Flip Implementations
// ========================================================================

impl Flip {
    /// The flip of a part over `area` that is turned around.
    pub(crate) fn about(area: Rect) -> Self {
        Self {
            ends: Some(area.ends()),
        }
    }

    /// The flip of a part over `area` of `frame` that is never turned
    /// around, as code: it turns around in a frame that is.
    pub(crate) fn unturned(frame: &Frame, area: Rect) -> Self {
        match frame.is_mirrored() {
            true => Self::about(area),
            false => Self::default(),
        }
    }

    /// Whether left and right are the other way around.
    pub(crate) fn is_on(self) -> bool {
        self.ends.is_some()
    }

    /// Runs `draw` on `frame` with what it draws and describes turned
    /// around, when the part is.
    pub(crate) fn drawn<R>(self, frame: &mut Frame, draw: impl FnOnce(&mut Frame) -> R) -> R {
        match self.ends {
            Some(ends) => frame.mirrored(Rect::new(0.0, 0.0, ends, 0.0), draw),
            None => draw(frame),
        }
    }

    /// The other side of `x` across the window.
    pub(crate) fn x(self, x: f32) -> f32 {
        self.ends.map_or(x, |ends| ends - x)
    }

    /// `point` turned around.
    pub(crate) fn point(self, point: Point) -> Point {
        Point {
            x: self.x(point.x),
            ..point
        }
    }

    /// `rect` turned around.
    pub(crate) fn rect(self, rect: Rect) -> Rect {
        self.ends.map_or(rect, |ends| rect.mirrored(ends))
    }

    /// The caret's cell `cell` turned around, for a caret drawn `width`
    /// pixels wide from its left: the caret itself stays where the text has
    /// it, and the cell goes on to its right as before.
    pub(crate) fn caret(self, cell: Rect, width: f32) -> Rect {
        Rect {
            x: self.rect(Rect { width, ..cell }).x,
            ..cell
        }
    }

    /// `key` with Left and Right traded.
    pub(crate) fn key(self, key: Key) -> Key {
        let code = match (self.is_on(), key.code) {
            (true, KeyCode::Left) => KeyCode::Right,
            (true, KeyCode::Right) => KeyCode::Left,
            (_, code) => code,
        };
        Key { code, ..key }
    }

    /// `icon` for the edges of what is turned around.
    pub(crate) fn icon(self, icon: CursorIcon) -> CursorIcon {
        match self.is_on() {
            true => icon.mirrored(),
            false => icon,
        }
    }

    /// `input` turned around.
    pub(crate) fn input(self, input: &Input) -> Cow<'_, Input> {
        if !self.is_on() {
            return Cow::Borrowed(input);
        }
        let place = |position: Option<Point>| position.map(|point| self.point(point));
        Cow::Owned(match input {
            Input::FileDropped(file) => {
                let mut file = file.clone();
                file.position = place(file.position);
                Input::FileDropped(file)
            }
            Input::FileHovered(file) => {
                let mut file = file.clone();
                file.position = place(file.position);
                Input::FileHovered(file)
            }
            Input::ImageDropped(image) => {
                let mut image = image.clone();
                image.position = place(image.position);
                Input::ImageDropped(image)
            }
            Input::Key(key) => Input::Key(self.key(*key)),
            Input::KeyReleased(key) => Input::KeyReleased(self.key(*key)),
            Input::PointerButton(button) => Input::PointerButton(ButtonInput {
                position: self.point(button.position),
                ..*button
            }),
            Input::PointerMoved(point) => Input::PointerMoved(self.point(*point)),
            Input::TextDropped(text) => {
                let mut text = text.clone();
                text.position = place(text.position);
                Input::TextDropped(text)
            }
            Input::Wheel(wheel) => {
                let back = |delta: Point| Point::new(-delta.x, delta.y);
                Input::Wheel(WheelInput {
                    delta: match wheel.delta {
                        WheelDelta::Lines(lines) => WheelDelta::Lines(back(lines)),
                        WheelDelta::Pixels(pixels) => WheelDelta::Pixels(back(pixels)),
                    },
                    position: self.point(wheel.position),
                    ..*wheel
                })
            }
            Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileHoverCancelled
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::PointerLeft => return Cow::Borrowed(input),
        })
    }
}

// ========================================================================
// Lands Implementations
// ========================================================================

impl Lands {
    /// Where it is drawn: in no part that is mirrored.
    pub(crate) const AS_DRAWN: Self = Self {
        mirrored: false,
        origin: 0.0,
    };

    /// Where a part lands that is mirrored about the middle of the stretch
    /// whose ends add up to `ends`, in this one.
    pub(crate) fn mirrored(self, ends: f32) -> Self {
        Self {
            mirrored: !self.mirrored,
            origin: self.x(ends),
        }
    }

    /// Where the part `flip` turns around lands, in this one.
    pub(crate) fn flipped(self, flip: Flip) -> Self {
        flip.ends.map_or(self, |ends| self.mirrored(ends))
    }

    /// Where `x` ends up.
    fn x(self, x: f32) -> f32 {
        match self.mirrored {
            true => self.origin - x,
            false => self.origin + x,
        }
    }

    /// Where `point` ends up.
    pub(crate) fn point(self, point: Point) -> Point {
        Point {
            x: self.x(point.x),
            ..point
        }
    }

    /// Where `rect` ends up.
    pub(crate) fn rect(self, rect: Rect) -> Rect {
        let left = match self.mirrored {
            true => rect.x + rect.width,
            false => rect.x,
        };
        Rect {
            x: self.x(left),
            ..rect
        }
    }

    /// Where a part lands in which this one is `self`: what [`Lands::rect`]
    /// undoes.
    fn back(self) -> Self {
        Self {
            origin: match self.mirrored {
                true => self.origin,
                false => -self.origin,
            },
            ..self
        }
    }

    /// What ends up at `rect`.
    pub(crate) fn rect_at(self, rect: Rect) -> Rect {
        self.back().rect(rect)
    }

    /// What ends up at `point`.
    pub(crate) fn point_at(self, point: Point) -> Point {
        self.back().point(point)
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::super::base::key::Mods;
    use super::super::super::input::event::PointerButton;
    use super::*;

    #[test]
    fn test_a_part_turned_back_inside_one_turned_around_lands_moved() {
        let window = Lands::AS_DRAWN.mirrored(Rect::new(0.0, 0.0, 100.0, 50.0).ends());
        let code = window.mirrored(Rect::new(10.0, 0.0, 30.0, 50.0).ends());
        assert!(window.mirrored && !code.mirrored);
        let mark = Rect::new(12.0, 5.0, 4.0, 4.0);
        assert_eq!(window.rect(mark), Rect::new(84.0, 5.0, 4.0, 4.0));
        assert_eq!(code.rect(mark), Rect::new(62.0, 5.0, 4.0, 4.0));
        for lands in [window, code] {
            assert_eq!(lands.rect_at(lands.rect(mark)), mark);
            let point = Point::new(13.0, 6.0);
            assert_eq!(lands.point_at(lands.point(point)), point);
        }
    }

    #[test]
    fn test_every_input_turned_around_twice_is_as_it_came() {
        let flip = Flip::about(Rect::new(10.0, 0.0, 100.0, 50.0));
        let at = Point::new(30.0, 5.0);
        let left = Key::new(KeyCode::Left, Mods::CTRL);
        let inputs = [
            Input::Key(left),
            Input::KeyReleased(left),
            Input::PointerMoved(at),
            Input::PointerButton(ButtonInput::press(PointerButton::Left, at)),
            Input::Wheel(WheelInput::new(
                WheelDelta::Pixels(Point::new(3.0, 4.0)),
                at,
            )),
        ];
        for input in inputs {
            let turned = flip.input(&input).into_owned();
            assert_ne!(turned, input);
            assert_eq!(flip.input(&turned).into_owned(), input);
        }
        assert_eq!(flip.key(left), Key::new(KeyCode::Right, Mods::CTRL));
        assert_eq!(flip.point(at), Point::new(90.0, 5.0));
    }
}
