//! Where popups go that do not fit in their window: a frame records what
//! they ask for, the runtime opens a window of its own for each, and the
//! next frame draws them where the window system put them, in the
//! coordinates of the window they belong to.

use super::super::base::geometry::Rect;

// ========================================================================
// Data Structures
// ========================================================================

/// Which side of its anchor a popup opens on, in a window laid out from left
/// to right; from right to left, left and right are the other way around.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PopupSide {
    /// Above the anchor, left edges aligned, as a card over the word it
    /// tells about. It flips below the anchor when only there it fits.
    Above,
    /// Below the anchor, left edges aligned, as a dropdown under a button
    /// or a context menu at the pointer. It flips above the anchor when
    /// only there it fits.
    Below,
    /// Right of the anchor, top edges aligned, as a submenu beside its
    /// item. It flips left of the anchor when only there it fits.
    Right,
}

/// A popup that asked for a window of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PopupRequest {
    /// What it opens beside.
    pub(crate) anchor: Rect,
    /// Whether the window is laid out from right to left, and the popup
    /// with it: right edges aligned, a submenu left of its item.
    pub(crate) from_right: bool,
    pub(crate) height: f32,
    pub(crate) side: PopupSide,
    pub(crate) width: f32,
}

/// What came of a [`PopupRequest`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PopupPlace {
    /// Where the popup is, or `None` when the window system refused it and
    /// it stays inside the window.
    pub(crate) rect: Option<Rect>,
    pub(crate) request: PopupRequest,
}

/// The popups of one frame outside its window. The default has no room for
/// any, so every popup stays inside.
#[derive(Debug, Default)]
pub(crate) struct PopupPlaces {
    /// What was asked for while drawing, each once.
    asked: Vec<PopupRequest>,
    /// How round the popups' corners are.
    corner_radius: f32,
    /// Where the popups asked for are drawn in this frame.
    drawn: Vec<Rect>,
    /// Whether the window system opens popups.
    has_room: bool,
    /// What came of the requests before.
    known: Vec<PopupPlace>,
    /// How far the largest shadow of a popup goes past its box.
    shadow: f32,
}

// ========================================================================
// PopupPlaces Implementations
// ========================================================================

impl PopupPlaces {
    /// Room outside the window, with what came of the requests `known`.
    pub(crate) fn new(known: Vec<PopupPlace>) -> Self {
        Self {
            asked: Vec::new(),
            corner_radius: 0.0,
            drawn: Vec::new(),
            has_room: true,
            known,
            shadow: 0.0,
        }
    }

    /// Asks for `request`, a popup that the window has room for only at
    /// `inside`, and gives where it is outside; `None` when it stays inside,
    /// as it does until the runtime has opened it.
    pub(crate) fn place(&mut self, request: PopupRequest, inside: Rect) -> Option<Rect> {
        if !self.has_room || !self.needs_room(&request, inside) {
            return None;
        }
        let known = self.known.iter().find(|place| place.request == request);
        // One new popup at a time: where the next goes, a submenu beside its
        // item, may depend on where this one lands.
        let is_waiting = self.asked.iter().any(|asked| !self.is_known(asked));
        if !self.asked.contains(&request) && (known.is_some() || !is_waiting) {
            self.asked.push(request);
        }
        let outside = match known {
            Some(place) => place.rect,
            None => self.resized(&request),
        };
        self.drawn.push(outside.unwrap_or(inside));
        outside
    }

    /// Notes that a box drawn over the window at `rect` has corners rounded
    /// by `radius` pixels, which are a popup's when one is drawn there.
    /// Without popups there is only the label of a drag.
    pub(crate) fn note_corners(&mut self, rect: Rect, radius: f32) {
        if !self.has_room || self.drawn.contains(&rect) {
            self.corner_radius = radius;
        }
    }

    /// Notes that a box drawn over the window casts a shadow `reach` pixels
    /// past its edge.
    pub(crate) fn note_shadow(&mut self, reach: f32) {
        self.shadow = self.shadow.max(reach);
    }

    /// How round the corners of the popups are, in pixels.
    pub(crate) fn corner_radius(&self) -> f32 {
        self.corner_radius
    }

    /// How far a shadow drawn over the window went past its box at most.
    pub(crate) fn shadow(&self) -> f32 {
        self.shadow
    }

    /// What was asked for while drawing, in the order drawn.
    pub(crate) fn into_asked(self) -> Vec<PopupRequest> {
        self.asked
    }

    /// Whether the window cuts the popup of `request` down, lays it over
    /// its own anchor, or holds only the popup it opens from outside.
    fn needs_room(&self, request: &PopupRequest, inside: Rect) -> bool {
        let is_cut = inside.width < request.width || inside.height < request.height;
        let covers = inside.intersection(&request.anchor).is_some();
        let opens_outside = self.known.iter().any(|place| {
            place.rect.is_some_and(|rect| {
                place.request != *request && rect.intersection(&request.anchor).is_some()
            })
        });
        is_cut || covers || opens_outside
    }

    /// Where `request` will about be when a popup of another size is open
    /// for the same anchor. Laid out inside until its window is resized, a
    /// list whose width goes by the rows in sight would ask for another
    /// size each time it is drawn.
    fn resized(&self, request: &PopupRequest) -> Option<Rect> {
        let PopupRequest {
            anchor,
            from_right,
            height,
            side,
            width,
        } = *request;
        let mut places = self.known.iter();
        let rect = places
            .find(|place| place.request.anchor == anchor && place.request.side == side)?
            .rect?;
        // It keeps the edge that is at the anchor.
        let keeps_right = match side {
            PopupSide::Above | PopupSide::Below => from_right,
            PopupSide::Right => rect.x < anchor.x,
        };
        let x = match keeps_right {
            true => rect.x + rect.width - width,
            false => rect.x,
        };
        let y = match rect.y < anchor.y && side != PopupSide::Right {
            true => rect.y + rect.height - height,
            false => rect.y,
        };
        Some(Rect::new(x, y, width, height))
    }

    /// Whether something came of `request` before.
    fn is_known(&self, request: &PopupRequest) -> bool {
        self.known.iter().any(|place| place.request == *request)
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    const MENU: PopupRequest = PopupRequest {
        anchor: Rect::new(10.0, 100.0, 40.0, 20.0),
        from_right: false,
        height: 300.0,
        side: PopupSide::Below,
        width: 80.0,
    };

    #[test]
    fn test_a_popup_leaves_the_window_only_where_it_would_be_cut_or_in_the_way() {
        let mut places = PopupPlaces::new(Vec::new());
        places.place(MENU, Rect::new(10.0, 120.0, 80.0, 300.0));
        assert!(places.asked.is_empty(), "it fits under its button");
        places.place(MENU, Rect::new(10.0, 0.0, 80.0, 200.0));
        assert_eq!(places.asked, [MENU], "cut");
        let mut places = PopupPlaces::new(Vec::new());
        places.place(MENU, Rect::new(10.0, 50.0, 80.0, 300.0));
        assert_eq!(places.asked, [MENU], "over its button");
        let mut nowhere = PopupPlaces::default();
        nowhere.place(MENU, Rect::new(10.0, 0.0, 80.0, 200.0));
        assert!(nowhere.asked.is_empty(), "no popups on this system");
    }

    #[test]
    fn test_a_popup_that_changes_size_stays_outside_at_its_anchor() {
        let place = PopupPlace {
            rect: Some(Rect::new(10.0, -200.0, 80.0, 300.0)),
            request: MENU,
        };
        let mut places = PopupPlaces::new(vec![place]);
        let shorter = PopupRequest {
            height: 250.0,
            width: 90.0,
            ..MENU
        };
        assert_eq!(
            places.place(shorter, Rect::new(10.0, 0.0, 90.0, 200.0)),
            Some(Rect::new(10.0, -150.0, 90.0, 250.0)),
            "still ending over its button"
        );
        assert_eq!(places.into_asked(), [shorter]);
    }

    #[test]
    fn test_a_submenu_waits_for_its_menu_and_then_follows_it_out() {
        let cut = Rect::new(10.0, 0.0, 80.0, 200.0);
        let submenu = PopupRequest {
            anchor: Rect::new(10.0, 350.0, 80.0, 20.0),
            from_right: false,
            height: 60.0,
            side: PopupSide::Right,
            width: 80.0,
        };
        let inside = Rect::new(90.0, 140.0, 80.0, 60.0);
        let mut first = PopupPlaces::new(Vec::new());
        assert_eq!(first.place(MENU, cut), None);
        assert_eq!(first.place(submenu, inside), None);
        assert_eq!(first.into_asked(), [MENU]);

        let rect = Rect::new(10.0, 120.0, 80.0, 300.0);
        let place = PopupPlace {
            rect: Some(rect),
            request: MENU,
        };
        let mut second = PopupPlaces::new(vec![place]);
        assert_eq!(second.place(MENU, cut), Some(rect));
        assert_eq!(second.place(submenu, inside), None);
        assert_eq!(second.into_asked(), [MENU, submenu]);
    }

    #[test]
    fn test_the_corners_are_those_of_the_popup_and_not_of_a_box_in_it() {
        let mut places = PopupPlaces::new(Vec::new());
        places.place(MENU, Rect::new(10.0, 0.0, 80.0, 200.0));
        // Still cut down to the window: it opens with the next frame.
        places.note_corners(Rect::new(10.0, 0.0, 80.0, 200.0), 8.0);
        places.note_corners(Rect::new(12.0, 4.0, 76.0, 20.0), 2.0);
        assert_eq!(places.corner_radius(), 8.0);
    }
}
