# Writing your own widget

Most of what an app needs is already an element in `misty::view`. When something is missing, take the first of these that fits:

1. A function that returns elements: `fn toolbar(app: &Notes) -> Element<'_, Notes>`. This is enough whenever the parts exist and only their arrangement is new.
2. `canvas`, which paints with a closure and reports presses and drags. Use it for a drawing that keeps no state of its own, such as a sparkline.
3. A `Widget`, put in the tree with `custom`. Use it when the thing keeps state between frames (a hover, a drag, a scroll offset) or takes keys.

This guide builds the third: a rating from one to five, set with a click or the arrow keys.

## The widget

A widget does two things: `handle` reacts to an input and says what came of it, and `draw` paints. It keeps only what the app has no use for (here the hover and the press) next to a copy of the value the app owns.

```rust
use misty::accesskit::{Node, Role as AccessRole};
use misty::view::{column, custom};
use misty::widgets::draw_label;
use misty::{
    App, Element, EventCx, FocusId, Frame, Input, Interaction, KeyCode, Mods, Point,
    PointerButton, Rect, Response, Role, Theme, Widget, WindowId,
};

/// The highest rating.
const HIGHEST: usize = 5;

/// A row of boxes, one lit for each point given.
#[derive(Default)]
struct Rating {
    /// The boxes as last drawn, for the pointer to be looked up in.
    boxes: Vec<Rect>,
    focused: bool,
    /// The box under the pointer.
    hovered: Option<usize>,
    /// The points given, from 0 to `HIGHEST`.
    value: usize,
}

/// What an input did to a rating.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RatingResponse {
    /// The user chose this many points.
    Chosen(usize),
    /// The input was not for the rating.
    Ignored,
}

impl Response for RatingResponse {
    fn is_ignored(&self) -> bool {
        *self == Self::Ignored
    }
}

impl Rating {
    fn box_at(&self, point: Point) -> Option<usize> {
        self.boxes.iter().position(|slot| slot.contains(point))
    }

    fn choose(&mut self, value: usize, cx: &mut EventCx<'_>) -> RatingResponse {
        self.value = value.min(HIGHEST);
        cx.request_redraw();
        RatingResponse::Chosen(self.value)
    }

    /// Describes the rating to screen readers.
    fn access(&self, frame: &mut Frame, id: FocusId) {
        let (Some(first), Some(last)) = (self.boxes.first(), self.boxes.last()) else {
            return;
        };
        let mut node = Node::new(AccessRole::Slider);
        node.set_label("Rating");
        node.set_numeric_value(self.value as f64);
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(HIGHEST as f64);
        let width = last.x + last.width - first.x;
        frame.access(id, Rect::new(first.x, first.y, width, first.height), node);
    }
}

impl Widget for Rating {
    type Output = ();
    type Response = RatingResponse;

    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> RatingResponse {
        match input {
            Input::PointerMoved(point) => {
                let hovered = self.box_at(*point);
                if hovered != self.hovered {
                    self.hovered = hovered;
                    cx.request_redraw();
                }
                RatingResponse::Ignored
            }
            Input::PointerLeft if self.hovered.take().is_some() => {
                cx.request_redraw();
                RatingResponse::Ignored
            }
            Input::PointerButton(button) if button.pressed && button.button == PointerButton::Left => {
                match self.box_at(button.position) {
                    Some(index) => self.choose(index + 1, cx),
                    None => RatingResponse::Ignored,
                }
            }
            Input::Key(key) if self.focused && key.mods == Mods::NONE => match key.code {
                KeyCode::Left => self.choose(self.value.saturating_sub(1), cx),
                KeyCode::Right => self.choose(self.value + 1, cx),
                _ => RatingResponse::Ignored,
            },
            _ => RatingResponse::Ignored,
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let cell = frame.cell_metrics();
        let scale = frame.scale_factor();
        let side = cell.height * 1.5;
        let gap = cell.width / 2.0;
        self.boxes = (0..HIGHEST)
            .map(|index| Rect::new(area.x + index as f32 * (side + gap), area.y, side, side))
            .collect();
        for (index, slot) in self.boxes.iter().enumerate() {
            let state = Interaction {
                hover: f32::from(u8::from(self.hovered == Some(index))),
                selected: index < self.value,
                ..Interaction::default()
            };
            let look = theme.look(Role::Item, state, scale);
            frame.draw_look(*slot, &look);
            let label = (index + 1).to_string();
            let origin = Point::new(
                slot.x + (side - cell.width) / 2.0,
                slot.y + (side - cell.height) / 2.0,
            );
            draw_label(frame, theme, &label, origin, look.ink);
        }
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    fn is_focused(&self) -> bool {
        self.focused
    }
}

struct Review {
    points: usize,
    theme: Theme,
}

impl App for Review {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        let rating = custom(Rating::default)
            .sync(|rating: &mut Rating| rating.value = self.points)
            .on_response(
                |_rating, response| match response {
                    RatingResponse::Chosen(points) => Some(points),
                    RatingResponse::Ignored => None,
                },
                |app: &mut Self, points| app.points = points,
            )
            .measure(|_rating, _width, cx| cx.cell.height * 1.5)
            .access(Rating::access);
        column([Element::from(rating).id("rating")])
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}

// The same app in a headless window: a click, then a key.
use misty::testing::TreeWindow;

let review = Review { points: 0, theme: Theme::dark() };
let mut window = TreeWindow::new(review, "Review", 400, 200);
window.press("<tab> <right> <right>");
assert_eq!(window.app().points, 2);
assert!(window.unlit_controls().is_empty());
```

## What to keep in mind

- **The app owns the value.** `sync` copies it in before each input and each frame, `on_response` carries a change back. Nothing else needs to agree.
- **Ask for a redraw only when something changed.** A widget that asks on every pointer move keeps the GPU busy for nothing.
- **Take colors from the theme.** `theme.look(role, interaction)` gives the fill, the outline, and the ink for each state, so the widget follows every theme, high contrast included.
- **Sizes are physical pixels.** Measure in cells (`frame.cell_metrics()`), or multiply by `frame.scale_factor()`.
- **Ignore what is not yours.** A key the widget leaves goes on to the app's keymap.
- **Describe it.** `access` is what makes the widget usable with a screen reader, and what lets a test find it by role and name.
- **Text input needs more.** A widget that edits text also gives `ime_caret`, so input methods know where to put their window. Embedding `misty::widgets::TextField` is usually the better way.

Animations work the same way: `about_to_wait` steps them, asks for a redraw, and returns when it next wants to be called.
