//! The icons misty draws itself, each an SVG document in `icons/`: a
//! button's cross, a fold's chevron, a severity's sign, and the frames of a
//! spinner. No icon is a character of a font, which would change with the
//! font and sit off center. Also the logical to physical pixel rounding the
//! sizes of bars and buttons go through.
//!
//! The shapes are those of the Frost icon pack's core symbols, on its grid
//! of 24 units, with strokes and level edges set so that they fall on whole
//! pixels at [`ICON_SIZE`].

use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

use super::super::base::geometry::Rect;
use super::super::base::notice::Severity;
use super::super::base::spinner;
use super::grid::BRAILLE_DOTS;
use super::image::Svg;

// ========================================================================
// Constants
// ========================================================================

/// The side of the square an icon on a bar or a small button is drawn in,
/// in logical pixels: its strokes are then a pixel thick. The shape itself
/// takes about half of it.
pub(crate) const ICON_SIZE: f32 = 15.0;

/// The share of a line of text's height the square of an icon set beside
/// that text takes.
const LINE_SHARE: f32 = 0.75;

/// A spinner frame's document: a cell twice as tall as wide, its dots to be
/// put in.
const SPINNER_CELL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 24">"#;

/// Where the first dot of a spinner's cell is, how far apart the dots are,
/// and their radius, in the document's units.
const SPINNER_FIRST: (f32, f32) = (3.5, 4.5);
const SPINNER_STEP: f32 = 5.0;
const SPINNER_RADIUS: f32 = 1.6;

/// How many icons there are.
const ICON_COUNT: usize = 21;

// ========================================================================
// Data Structures
// ========================================================================

/// An icon misty draws itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Icon {
    /// A crossed circle, for a refusal.
    Ban,
    /// A check mark, for a menu item that is on.
    Check,
    /// A downward-pointing angle, for an open fold and a list to open.
    ChevronDown,
    /// A left-pointing angle, for stepping back.
    ChevronLeft,
    /// A right-pointing angle, for stepping forward and a closed fold.
    ChevronRight,
    /// An upward-pointing angle, for an ascending sort.
    ChevronUp,
    /// A diagonal cross, for closing.
    Close,
    /// A disc, for a radio item that is on and a row's mark.
    Dot,
    /// A cross in a circle, for an error.
    Error,
    /// An information sign.
    Info,
    /// A square outline, for filling the screen.
    Maximize,
    /// Three level lines, for a menu.
    Menu,
    /// A level line, for taking away and minimizing.
    Minus,
    /// Three dots in a row, for what did not fit.
    More,
    /// An upright cross, for adding.
    Plus,
    /// Two overlapping square outlines, for leaving the full screen.
    Restore,
    /// A magnifying glass, for searching.
    Search,
    /// A checked box, for a task that is done.
    TaskDone,
    /// An empty box, for a task to do.
    TaskOpen,
    /// A heavy check mark, for a filled check box.
    Tick,
    /// A warning sign.
    Warning,
}

// ========================================================================
// Icon Implementations
// ========================================================================

impl Icon {
    /// Every icon, for tests to know one by its picture.
    #[cfg(test)]
    pub(crate) const ALL: [Self; ICON_COUNT] = [
        Self::Ban,
        Self::Check,
        Self::ChevronDown,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::ChevronUp,
        Self::Close,
        Self::Dot,
        Self::Error,
        Self::Info,
        Self::Maximize,
        Self::Menu,
        Self::Minus,
        Self::More,
        Self::Plus,
        Self::Restore,
        Self::Search,
        Self::TaskDone,
        Self::TaskOpen,
        Self::Tick,
        Self::Warning,
    ];

    /// The sign that marks `severity` before a message.
    pub(crate) fn of_severity(severity: Severity) -> Self {
        match severity {
            Severity::Error => Self::Error,
            Severity::Info => Self::Info,
            Severity::Refusal => Self::Ban,
            Severity::Warning => Self::Warning,
        }
    }

    /// The icon's document, parsed once. Never `None`: a test parses each.
    pub(crate) fn svg(self) -> Option<&'static Svg> {
        static PARSED: [OnceLock<Option<Svg>>; ICON_COUNT] =
            [const { OnceLock::new() }; ICON_COUNT];
        PARSED[self as usize]
            .get_or_init(|| Svg::parse(self.document()).ok())
            .as_ref()
    }

    /// The icon as it is in a window laid out from right to left, where one
    /// that points along the line points the other way.
    pub(crate) fn mirrored(self) -> Self {
        match self {
            Self::ChevronLeft => Self::ChevronRight,
            Self::ChevronRight => Self::ChevronLeft,
            Self::Ban
            | Self::Check
            | Self::ChevronDown
            | Self::ChevronUp
            | Self::Close
            | Self::Dot
            | Self::Error
            | Self::Info
            | Self::Maximize
            | Self::Menu
            | Self::Minus
            | Self::More
            | Self::Plus
            | Self::Restore
            | Self::Search
            | Self::TaskDone
            | Self::TaskOpen
            | Self::Tick
            | Self::Warning => self,
        }
    }

    /// The icon's SVG document.
    fn document(self) -> &'static [u8] {
        match self {
            Self::Ban => include_bytes!("icons/ban.svg"),
            Self::Check => include_bytes!("icons/check.svg"),
            Self::ChevronDown => include_bytes!("icons/chevron-down.svg"),
            Self::ChevronLeft => include_bytes!("icons/chevron-left.svg"),
            Self::ChevronRight => include_bytes!("icons/chevron-right.svg"),
            Self::ChevronUp => include_bytes!("icons/chevron-up.svg"),
            Self::Close => include_bytes!("icons/close.svg"),
            Self::Dot => include_bytes!("icons/dot.svg"),
            Self::Error => include_bytes!("icons/error.svg"),
            Self::Info => include_bytes!("icons/info.svg"),
            Self::Maximize => include_bytes!("icons/maximize.svg"),
            Self::Menu => include_bytes!("icons/menu.svg"),
            Self::Minus => include_bytes!("icons/minus.svg"),
            Self::More => include_bytes!("icons/more.svg"),
            Self::Plus => include_bytes!("icons/plus.svg"),
            Self::Restore => include_bytes!("icons/restore.svg"),
            Self::Search => include_bytes!("icons/search.svg"),
            Self::TaskDone => include_bytes!("icons/task-done.svg"),
            Self::TaskOpen => include_bytes!("icons/task-open.svg"),
            Self::Tick => include_bytes!("icons/tick.svg"),
            Self::Warning => include_bytes!("icons/warning.svg"),
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The spinner frame `glyph`, one of [`spinner::FRAMES`], as an icon a
/// text cell large, its dots where a terminal has them; `None` for any
/// other character.
pub(crate) fn spinner_frame(glyph: char) -> Option<&'static Svg> {
    static FRAMES: LazyLock<HashMap<char, Svg>> = LazyLock::new(|| {
        let frames = spinner::FRAMES.iter();
        frames
            .filter_map(|&glyph| {
                Some((glyph, Svg::parse(spinner_document(glyph).as_bytes()).ok()?))
            })
            .collect()
    });
    FRAMES.get(&glyph)
}

/// The document of the braille character `glyph`: a disc for each of its
/// dots.
fn spinner_document(glyph: char) -> String {
    let dots = u32::from(glyph);
    let discs: String = BRAILLE_DOTS
        .iter()
        .enumerate()
        .filter(|(bit, _)| dots & (1 << bit) != 0)
        .map(|(_, &(column, row))| {
            let x = SPINNER_FIRST.0 + f32::from(column) * SPINNER_STEP;
            let y = SPINNER_FIRST.1 + f32::from(row) * SPINNER_STEP;
            format!(r#"<circle cx="{x}" cy="{y}" r="{SPINNER_RADIUS}"/>"#)
        })
        .collect();
    format!("{SPINNER_CELL}{discs}</svg>")
}

/// The square `side` pixels wide in the middle of `area`, on whole pixels.
pub(crate) fn centered(area: Rect, side: f32) -> Rect {
    Rect::new(
        (area.x + (area.width - side) / 2.0).round(),
        (area.y + (area.height - side) / 2.0).round(),
        side,
        side,
    )
}

/// The side of the square of an icon beside text whose lines are `line`
/// pixels tall.
pub(crate) fn line_side(line: f32) -> f32 {
    (line * LINE_SHARE).round()
}

/// `size` logical pixels in whole physical pixels, at least one.
pub(crate) fn logical(size: f32, scale_factor: f64) -> f32 {
    (size * scale_factor as f32).round().max(1.0)
}

/// The four edges of `square`, each `stroke` thick.
pub(crate) fn outline(square: Rect, stroke: f32) -> [Rect; 4] {
    let Rect {
        height,
        width,
        x,
        y,
    } = square;
    [
        Rect::new(x, y, width, stroke),
        Rect::new(x, y + height - stroke, width, stroke),
        Rect::new(x, y, stroke, height),
        Rect::new(x + width - stroke, y, stroke, height),
    ]
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The opacity of each pixel of `svg` drawn `width` by `height`.
    fn coverage(svg: &Svg, width: u32, height: u32) -> Vec<u8> {
        let raster = svg.rasterize(width, height).expect("a raster");
        raster.pixels.chunks(4).map(|pixel| pixel[3]).collect()
    }

    #[test]
    fn test_every_icon_draws_something_of_its_own() {
        let side = ICON_SIZE as u32;
        let drawn = Icon::ALL.map(|icon| {
            let svg = icon
                .svg()
                .unwrap_or_else(|| panic!("{icon:?} does not parse"));
            coverage(svg, side, side)
        });
        for (index, pixels) in drawn.iter().enumerate() {
            assert!(
                pixels.iter().any(|&alpha| alpha > 0x80),
                "{:?}",
                Icon::ALL[index]
            );
            assert!(
                !drawn[..index].contains(pixels),
                "{:?} is another's",
                Icon::ALL[index]
            );
        }
    }

    #[test]
    fn test_level_strokes_fall_on_whole_pixels() {
        let side = ICON_SIZE as u32;
        for icon in [Icon::Minus, Icon::Plus] {
            let pixels = coverage(icon.svg().expect("it parses"), side, side);
            let middle = (side / 2 * side + side / 2) as usize;
            assert_eq!(pixels[middle], 0xff, "{icon:?} is solid at its middle");
            let (above, below) = (middle - side as usize - 2, middle + side as usize - 2);
            assert_eq!(
                (pixels[above], pixels[below]),
                (0, 0),
                "{icon:?} is a pixel thick"
            );
        }
    }

    #[test]
    fn test_a_spinner_turns_through_frames_that_differ() {
        let frames: Vec<Vec<u8>> = spinner::FRAMES
            .iter()
            .map(|&glyph| coverage(spinner_frame(glyph).expect("a frame"), 10, 20))
            .collect();
        for (index, frame) in frames.iter().enumerate() {
            assert!(!frames[..index].contains(frame), "frame {index}");
        }
        assert!(spinner_frame('x').is_none());
    }
}
