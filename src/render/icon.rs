//! The generic icons that come with misty, for its own widgets and for
//! apps, each an SVG document in `icons/`, and the frames of a spinner. No icon is a character of a font, which would change with the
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

// ========================================================================
// Macros
// ========================================================================

/// Makes [`Icon`] of one line for each icon: its variant and its name, which
/// its document in `icons/` is named by.
macro_rules! icons {
    ($($(#[$doc:meta])* $icon:ident => $name:literal,)*) => {
        /// A generic icon that comes with misty, one color and drawn to match
        /// the others, for what most apps need: give it to any widget that
        /// takes an icon, or draw it with
        /// [`Frame::draw_icon`](crate::Frame::draw_icon). A picture of the
        /// app's own is an [`Svg`] it parses itself; [`AnyIcon`](crate::AnyIcon) is either.
        ///
        /// ```
        /// use misty::Icon;
        /// use misty::view::{Button, icon_button};
        ///
        /// struct Editor {
        ///     saved: bool,
        /// }
        ///
        /// let save: Button<'_, Editor> = icon_button(Icon::Save, "Save")
        ///     .on_click(|editor: &mut Editor| editor.saved = true);
        /// # let _ = save;
        /// ```
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        #[non_exhaustive]
        pub enum Icon {
            $($(#[$doc])* $icon,)*
        }

        impl Icon {
            /// Every icon, by name.
            pub const ALL: &'static [Self] = &[$(Self::$icon,)*];

            /// Its name (`arrow-down`), which
            /// [`IconSet::with_misty_icons`](crate::IconSet::with_misty_icons)
            /// keeps it by.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$icon => $name,)*
                }
            }

            /// Its SVG document as bytes, for an app that draws it with a
            /// renderer of its own.
            pub fn document(self) -> &'static [u8] {
                match self {
                    $(Self::$icon => include_bytes!(concat!("icons/", $name, ".svg")),)*
                }
            }
        }
    };
}

icons! {
    /// A storage box, for putting away.
    Archive => "archive",
    /// An arrow down.
    ArrowDown => "arrow-down",
    /// An arrow to the left, for going back.
    ArrowLeft => "arrow-left",
    /// An arrow to the right, for going forward.
    ArrowRight => "arrow-right",
    /// An arrow up, for the folder above.
    ArrowUp => "arrow-up",
    /// A crossed circle, for a refusal.
    Ban => "ban",
    /// A bell, for notifications.
    Bell => "bell",
    /// A bell with a dot, for notifications not yet read.
    BellDot => "bell-dot",
    /// A book, for documentation.
    Book => "book",
    /// A bookmark.
    Bookmark => "bookmark",
    /// A filled bookmark, for a page that has one.
    BookmarkFilled => "bookmark-filled",
    /// A calendar page.
    Calendar => "calendar",
    /// A capital letter and a small one, for whether their case counts.
    CaseSensitive => "case-sensitive",
    /// A bar chart.
    ChartBar => "chart-bar",
    /// A bubble holding lines, for a conversation.
    Chat => "chat",
    /// A check mark, for a menu item that is on.
    Check => "check",
    /// A check mark in a circle, for success.
    CheckCircle => "check-circle",
    /// A checked box, for a task that is done.
    CheckboxChecked => "checkbox-checked",
    /// An empty box, for a task to do.
    CheckboxEmpty => "checkbox-empty",
    /// Lines behind check marks, for a list of tasks.
    Checklist => "checklist",
    /// A downward-pointing angle, for an open fold and a list to open.
    ChevronDown => "chevron-down",
    /// A left-pointing angle, for stepping back.
    ChevronLeft => "chevron-left",
    /// A right-pointing angle, for stepping forward and a closed fold.
    ChevronRight => "chevron-right",
    /// An upward-pointing angle, for an ascending sort.
    ChevronUp => "chevron-up",
    /// A filled circle, for a state that is on.
    CircleFilled => "circle-filled",
    /// An empty circle, for a state that is off.
    CircleOutline => "circle-outline",
    /// A clock face, for a time.
    Clock => "clock",
    /// A diagonal cross, for closing.
    Close => "close",
    /// A cloud, for what is kept online.
    Cloud => "cloud",
    /// Angles pointing in, for collapsing every branch.
    CollapseAll => "collapse-all",
    /// A circle half filled, for switching between dark and light.
    ColorMode => "color-mode",
    /// A prompt in a window, for finding a command.
    CommandPalette => "command-palette",
    /// An empty bubble, for a remark.
    Comment => "comment",
    /// Two sheets, for copying.
    Copy => "copy",
    /// Scissors, for cutting.
    Cut => "cut",
    /// A drum, for a database.
    Database => "database",
    /// A disc, for a radio item that is on and a row's mark.
    Dot => "dot",
    /// An arrow into a tray, for downloading.
    Download => "download",
    /// A pencil, for editing.
    Edit => "edit",
    /// A cross in a circle, for an error.
    Error => "error",
    /// Angles pointing out, for expanding every branch.
    ExpandAll => "expand-all",
    /// Building blocks, for extensions.
    Extensions => "extensions",
    /// An open eye, for showing.
    Eye => "eye",
    /// A crossed eye, for hiding.
    EyeOff => "eye-off",
    /// A sheet, for a file.
    File => "file",
    /// A sheet with a plus, for a new file.
    FileNew => "file-new",
    /// A funnel, for filtering.
    Filter => "filter",
    /// Corners around a box, for fitting all in the view.
    FitView => "fit-view",
    /// A folder.
    Folder => "folder",
    /// A folder with a plus, for a new folder.
    FolderNew => "folder-new",
    /// An open folder.
    FolderOpen => "folder-open",
    /// Four corners apart, for filling the screen.
    Fullscreen => "fullscreen",
    /// Four corners drawn in, for leaving the full screen.
    FullscreenExit => "fullscreen-exit",
    /// A globe, for the web or a language.
    Globe => "globe",
    /// Two columns of dots, for a handle to drag by.
    GripVertical => "grip-vertical",
    /// A heart, for a favorite.
    Heart => "heart",
    /// A filled heart, for one that is a favorite.
    HeartFilled => "heart-filled",
    /// A clock turning back, for what was done before.
    History => "history",
    /// A house, for the start.
    Home => "home",
    /// A picture.
    Image => "image",
    /// A tray, for what has come in.
    Inbox => "inbox",
    /// An information sign.
    Info => "info",
    /// A key, for a secret.
    Key => "key",
    /// A keyboard, for shortcuts.
    Keyboard => "keyboard",
    /// Four squares, for a grid of tiles.
    LayoutGrid => "layout-grid",
    /// A light bulb, for a hint.
    Lightbulb => "lightbulb",
    /// A link of a chain.
    Link => "link",
    /// An arrow leaving a box, for a link opening elsewhere.
    LinkExternal => "link-external",
    /// Lines behind bullets, for a list.
    List => "list",
    /// Lines set in, for a tree.
    ListTree => "list-tree",
    /// A closed padlock, for what is locked.
    Lock => "lock",
    /// An arrow into a door, for signing in.
    Login => "login",
    /// An arrow out of a door, for signing out.
    Logout => "logout",
    /// An envelope.
    Mail => "mail",
    /// A square outline, for filling the screen.
    Maximize => "maximize",
    /// Three level lines, for a menu.
    Menu => "menu",
    /// A microphone.
    Mic => "mic",
    /// A level line, for taking away and minimizing.
    Minus => "minus",
    /// A screen.
    Monitor => "monitor",
    /// A moon, for a dark theme.
    Moon => "moon",
    /// Three dots in a row, for what did not fit.
    More => "more",
    /// Three dots in a column, for a menu of more.
    MoreVertical => "more-vertical",
    /// A note, for music.
    Music => "music",
    /// A parcel, for a package.
    Package => "package",
    /// A painter's palette, for colors and themes.
    Palette => "palette",
    /// A window with a panel at its bottom.
    PanelBottom => "panel-bottom",
    /// A window with a panel at its left, for a sidebar.
    PanelLeft => "panel-left",
    /// A window with a panel at its right.
    PanelRight => "panel-right",
    /// A paper clip, for an attachment.
    Paperclip => "paperclip",
    /// A clipboard, for pasting.
    Paste => "paste",
    /// Two bars, for pausing.
    Pause => "pause",
    /// A pin, for keeping in place.
    Pin => "pin",
    /// A triangle, for playing or running.
    Play => "play",
    /// A play mark in a circle, for running.
    PlayCircle => "play-circle",
    /// An upright cross, for adding.
    Plus => "plus",
    /// A printer.
    Printer => "printer",
    /// A beating line, for activity.
    Pulse => "pulse",
    /// A question mark in a circle, for help.
    Question => "question",
    /// An arrow turning on, for doing again.
    Redo => "redo",
    /// Arrows in a ring, for loading again.
    Refresh => "refresh",
    /// Two overlapping square outlines, for leaving the full screen.
    Restore => "restore",
    /// A disk, for saving.
    Save => "save",
    /// A magnifying glass, for searching.
    Search => "search",
    /// A paper plane, for sending.
    Send => "send",
    /// A gear, for settings.
    Settings => "settings",
    /// Joined dots, for sharing.
    Share => "share",
    /// A shield, for security.
    Shield => "shield",
    /// Sliders, for options to adjust.
    Sliders => "sliders",
    /// Lines growing by an arrow, for sorting up.
    SortAsc => "sort-asc",
    /// Lines shrinking by an arrow, for sorting down.
    SortDesc => "sort-desc",
    /// A box split by an upright line, for areas side by side.
    SplitHorizontal => "split-horizontal",
    /// A box split by a level line, for areas one above the other.
    SplitVertical => "split-vertical",
    /// A star, for marking.
    Star => "star",
    /// A filled star, for one that is marked.
    StarFilled => "star-filled",
    /// A small square, for stopping.
    Stop => "stop",
    /// A square in a circle, for stopping what runs.
    StopCircle => "stop-circle",
    /// A sun, for a light theme.
    Sun => "sun",
    /// A table.
    Table => "table",
    /// A label on a string.
    Tag => "tag",
    /// A heavy check mark, for a filled check box.
    Tick => "tick",
    /// A bin, for deleting.
    Trash => "trash",
    /// An arrow turning back, for undoing.
    Undo => "undo",
    /// An open padlock, for what is not locked.
    Unlock => "unlock",
    /// A crossed pin, for letting go.
    Unpin => "unpin",
    /// An arrow out of a tray, for uploading.
    Upload => "upload",
    /// A person.
    User => "user",
    /// Two people, for a group.
    Users => "users",
    /// A play mark in a frame, for a video.
    Video => "video",
    /// A loudspeaker sounding.
    Volume => "volume",
    /// A silent loudspeaker.
    VolumeMute => "volume-mute",
    /// A warning sign.
    Warning => "warning",
    /// A wrench, for tools.
    Wrench => "wrench",
    /// A magnifying glass with a plus.
    ZoomIn => "zoom-in",
    /// A magnifying glass with a minus.
    ZoomOut => "zoom-out",
}

// ========================================================================
// Icon Implementations
// ========================================================================

impl Icon {
    /// The sign that marks `severity` before a message.
    pub(crate) fn of_severity(severity: Severity) -> Self {
        match severity {
            Severity::Error => Self::Error,
            Severity::Info => Self::Info,
            Severity::Refusal => Self::Ban,
            Severity::Warning => Self::Warning,
        }
    }

    /// It as an SVG document, parsed on its first use and kept from then on.
    pub fn svg(self) -> &'static Svg {
        static PARSED: [OnceLock<Svg>; Icon::ALL.len()] =
            [const { OnceLock::new() }; Icon::ALL.len()];
        PARSED[self as usize].get_or_init(|| {
            Svg::parse(self.document()).expect("every icon's document is parsed in a test")
        })
    }

    /// The icon as it is in a window laid out from right to left, where one
    /// that points along the line points the other way.
    pub(crate) fn mirrored(self) -> Self {
        match self {
            Self::ArrowLeft => Self::ArrowRight,
            Self::ArrowRight => Self::ArrowLeft,
            Self::ChevronLeft => Self::ChevronRight,
            Self::ChevronRight => Self::ChevronLeft,
            icon => icon,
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

/// Whether `svg` is a frame of a spinner.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn is_spinner(svg: &Svg) -> bool {
    let mut frames = spinner::FRAMES.iter();
    frames.any(|&glyph| spinner_frame(glyph) == Some(svg))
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
        let drawn: Vec<Vec<u8>> = Icon::ALL
            .iter()
            .map(|icon| coverage(icon.svg(), side, side))
            .collect();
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
            let pixels = coverage(icon.svg(), side, side);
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
