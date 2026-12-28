//! How a window is opened: [`WindowOptions`] and the choices it holds,
//! among them the [`WindowGeometry`] an app saved when the window last
//! closed, to open it where the user left it.
//!
//! A popup window, such as a dictionary's lookup popup over another app,
//! is a window with [`Decorations::Frameless`], [`WindowLevel::AlwaysOnTop`],
//! no task bar entry ([`WindowOptions::with_taskbar`]), and a position
//! ([`WindowOptions::with_position`]), hidden again by the app on
//! [`Input::FocusLost`](crate::Input::FocusLost) with
//! [`EventCx::set_visible`](crate::EventCx::set_visible).
//! What each window system allows:
//!
//! - Position: X11, Windows, and macOS place a window where it asks, and
//!   [`EventCx::move_window`](crate::EventCx::move_window) moves it.
//!   Wayland lets no app place its own top-level windows: the compositor
//!   does, and both are ignored there.
//! - The pointer: no window system tells misty where the pointer is
//!   outside its own windows. Inside one, an input's position plus the
//!   window's [`WindowGeometry::position`] is the pointer on the desktop
//!   (not on Wayland, which does not say where windows are).
//! - Always on top: X11, Windows, and macOS; Wayland has no such request.
//! - A parent ([`WindowOptions::with_parent`]): a window stays above its
//!   parent and off the task bar on X11, Wayland, and Windows, and also
//!   moves with it on macOS. Where winit opens the windows, only Windows
//!   has it so. A modal one blocks its parent everywhere.
//! - Size limits: all four; a tiling window manager may pass over them.
//! - No task bar entry: Windows; on X11 the window is marked a utility
//!   window, which most window managers keep off the task bar; macOS shows
//!   apps in the Dock, never windows, and Wayland has no such request.
//! - Opening without the keyboard ([`WindowOptions::with_active`]):
//!   Windows and macOS through the system's own request; X11 through the
//!   EWMH hint that a window wants no focus when first shown, which window
//!   managers that follow EWMH honor; Wayland has no such request, and the
//!   compositor decides. The first window asks for the keyboard there only
//!   with the token of whatever started the app (`XDG_ACTIVATION_TOKEN`),
//!   which shows that the user did. An app
//!   that `tools/dev/watch.sh` restarts after a rebuild opens its first
//!   window so, where the last one was, unless that one had the keyboard.
//! - Transparency: where the GPU surface composites with alpha (most
//!   Wayland and macOS setups, Windows with a compositing surface); on
//!   others the window stays opaque.

use std::fmt::{self, Display, Formatter};
use std::str::FromStr;

use thiserror::Error;

use super::super::platform::window_id::WindowId;
use super::super::render::DEFAULT_BUDGET_BYTES;
use super::super::render::font::{Font, UiFont};
use super::super::render::image::Image;
use super::super::window::{
    self, ActiveLoop, IconPixels, LogicalPosition, LogicalSize, Parent, SizeLimits,
    WindowAttributes,
};

// ========================================================================
// Constants
// ========================================================================

/// The radius a frameless window's corners are rounded by unless
/// [`WindowOptions::with_rounded_corners`] or
/// [`WindowOptions::with_square_corners`] says otherwise, in logical pixels.
const DEFAULT_CORNER_RADIUS: u16 = 8;

/// The size a window opens at unless [`WindowOptions::with_size`] says
/// otherwise, in logical pixels.
const DEFAULT_SIZE: Size = Size::new(960, 600);

/// The word that ends the text form of a maximized window's geometry.
const MAXIMIZED_WORD: &str = "maximized";

/// What separates a position's two numbers in the text form.
const POSITION_SEPARATOR: char = ',';

/// What separates a size's width and height in the text form.
const SIZE_SEPARATOR: char = 'x';

// ========================================================================
// Data Structures
// ========================================================================

/// How to open a window. Start from [`WindowOptions::new`] and change what
/// you need with the `with_` methods.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowOptions {
    /// Whether the window takes the keyboard and comes to the front when
    /// it opens.
    active: bool,
    /// The name the desktop knows the app by (its desktop entry's), or
    /// `None` for the system's default.
    app_id: Option<String>,
    /// Whether the system draws the title bar and border.
    decorations: Decorations,
    /// The font text is drawn in.
    font: Font,
    /// The picture the system shows for the window, or `None` for its
    /// default.
    icon: Option<Image>,
    /// Whether the window stays above others.
    level: WindowLevel,
    /// Which Option keys are Alt on macOS rather than typing characters.
    option_as_alt: OptionAsAlt,
    /// Whether the window opens maximized.
    maximized: bool,
    /// The font proportional text is drawn in.
    ui_font: UiFont,
    /// The largest size the user may resize to, or `None` for no limit.
    max_size: Option<Size>,
    /// The smallest size the user may resize to, or `None` for no limit.
    min_size: Option<Size>,
    /// The window this one belongs to.
    parent: Option<Parent>,
    /// Where the window opens, or `None` to let the system place it.
    position: Option<Position>,
    /// Whether the user may resize the window.
    resizable: bool,
    /// The radius a frameless window's corners are rounded by, in logical
    /// pixels, or `None` for square corners.
    rounded_corners: Option<u16>,
    /// When the window becomes visible.
    show: ShowPolicy,
    /// The size the window opens at.
    size: Size,
    /// Whether the window has an entry in the task bar.
    taskbar: bool,
    /// The most bytes of picture textures the window keeps on the GPU.
    texture_budget: usize,
    /// The title the system shows in its title bar, task bar, and switcher.
    title: String,
    /// Whether what the app leaves transparent shows the desktop behind.
    transparent: bool,
}

/// Which Option keys on a Mac keyboard are Alt, so a chord with them
/// arrives as `M-` rather than as the character macOS types with Option.
/// Other systems have no Option key and ignore it.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum OptionAsAlt {
    /// Both Option keys.
    Both,
    /// The left Option key; the right one types characters.
    Left,
    /// Neither: Option types characters, as macOS has it (the default).
    #[default]
    None,
    /// The right Option key; the left one types characters.
    Right,
}

/// A window's inner size (its content, without the system frame) in logical
/// pixels, which the system scales by the display's scale factor.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Size {
    /// The height in logical pixels.
    pub height: u32,
    /// The width in logical pixels.
    pub width: u32,
}

/// Where a window's outer top left corner is (its system frame included,
/// if any) on the desktop, in logical pixels: `x` from the left, `y` from
/// the top, negative on a display left of or above the primary one.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Position {
    /// Logical pixels from the left of the desktop.
    pub x: i32,
    /// Logical pixels from the top of the desktop.
    pub y: i32,
}

/// Where a window is and how big, to save when it closes and hand back to
/// [`WindowOptions::with_geometry`] when it opens again. Read it with
/// [`EventCx::geometry`](crate::EventCx::geometry).
/// While a window is maximized, its position and size are those it goes
/// back to when restored.
///
/// It reads and writes a plain text form for an app's settings file: the
/// position, the size, and `maximized` when it is, such as
/// `120,80 1280x720` or `120,80 1280x720 maximized`; just `1280x720` when
/// the window system does not tell windows where they are (Wayland).
///
/// ```
/// use misty::WindowGeometry;
///
/// let geometry: WindowGeometry = "120,80 1280x720 maximized".parse().unwrap();
/// assert!(geometry.maximized);
/// assert_eq!(geometry.to_string(), "120,80 1280x720 maximized");
/// ```
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WindowGeometry {
    /// Whether the window is maximized.
    pub maximized: bool,
    /// Where the window is, or `None` where the window system does not
    /// say.
    pub position: Option<Position>,
    /// The window's inner size.
    pub size: Size,
}

/// Why text is not a [`WindowGeometry`].
#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[non_exhaustive]
pub enum GeometryError {
    /// The text is not in the geometry's form.
    #[error(
        "`{0}` is not a window geometry: write `X,Y WIDTHxHEIGHT`, then `maximized` if it is, \
         such as `120,80 1280x720` or `1280x720 maximized` (the position may be left out)"
    )]
    Malformed(String),
    /// The size has no width or no height.
    #[error("`{0}` is no window size: a window is at least 1x1, such as `1280x720`")]
    ZeroSize(String),
}

/// One display of the desktop, as
/// [`EventCx::displays`](crate::EventCx::displays) lists them.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DisplayInfo {
    /// Its top left corner on the desktop, in logical pixels of its own
    /// scale: a window opened at this position is in that corner.
    pub position: Position,
    /// Its physical pixels per logical pixel.
    pub scale_factor: f64,
    /// Its size in logical pixels, the task bar and panels included.
    pub size: Size,
}

/// Who draws the frame around a window.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum Decorations {
    /// No system title bar or border: the app draws its own title bar. On
    /// Windows the system drop shadow and thin edge are kept.
    Frameless,
    /// The system's own title bar and border.
    #[default]
    System,
}

/// Whether a window stays above the others.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum WindowLevel {
    /// Above every window that is not on top itself, as a popup or a
    /// floating tool is. Wayland does not allow it.
    AlwaysOnTop,
    /// Stacked with the others, raised when the user picks it.
    #[default]
    Normal,
}

/// When a new window becomes visible.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum ShowPolicy {
    /// Hidden until its first frame has been presented, so it never shows an
    /// empty or garbage surface. On Wayland, where a window cannot be hidden,
    /// it appears with its first frame anyway.
    #[default]
    AfterFirstFrame,
    /// Visible as soon as it is created, before anything is drawn.
    Immediately,
}

// ========================================================================
// WindowOptions Implementations
// ========================================================================

impl WindowOptions {
    /// A window titled `title`, at a default size, with system decorations,
    /// drawing text in the desktop's size ([`Font::desktop`]), shown after
    /// its first frame.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            active: true,
            app_id: None,
            decorations: Decorations::default(),
            font: Font::desktop(),
            icon: None,
            level: WindowLevel::default(),
            maximized: false,
            option_as_alt: OptionAsAlt::default(),
            max_size: None,
            min_size: None,
            parent: None,
            position: None,
            resizable: true,
            show: ShowPolicy::default(),
            size: DEFAULT_SIZE,
            ui_font: UiFont::desktop(),
            taskbar: true,
            texture_budget: DEFAULT_BUDGET_BYTES,
            title: title.into(),
            transparent: false,
            rounded_corners: Some(DEFAULT_CORNER_RADIUS),
        }
    }

    /// These options with the Option keys `option_as_alt` names acting as
    /// Alt on macOS.
    pub fn with_option_as_alt(self, option_as_alt: OptionAsAlt) -> Self {
        Self {
            option_as_alt,
            ..self
        }
    }

    /// These options with the frame drawn as `decorations` says.
    pub fn with_decorations(self, decorations: Decorations) -> Self {
        Self {
            decorations,
            ..self
        }
    }

    /// These options with the cell grid's text drawn in `font`.
    pub fn with_font(self, font: Font) -> Self {
        Self { font, ..self }
    }

    /// These options with proportional text (labels, buttons, pages,
    /// paragraphs) drawn in `ui_font` rather than the desktop's
    /// ([`UiFont::desktop`]).
    pub fn with_ui_font(self, ui_font: UiFont) -> Self {
        Self { ui_font, ..self }
    }

    /// These options with `icon` as the picture the system shows for the
    /// window, in its title bar, task bar, and switcher, on X11 and
    /// Windows; Wayland and macOS take an app's icon from its desktop entry
    /// or bundle instead. A square of 32 to 256 pixels a side suits every
    /// system. [`EventCx::set_icon`](crate::EventCx::set_icon)
    /// changes it later.
    pub fn with_icon(self, icon: Image) -> Self {
        Self {
            icon: Some(icon),
            ..self
        }
    }

    /// These options naming the app to the desktop as `app_id`, the name of
    /// its desktop entry (`StartupWMClass`), so the desktop groups its
    /// windows under that entry's icon and name: the Wayland app id and
    /// the X11 window class. Other systems take it from the bundle or the
    /// executable and ignore it.
    pub fn with_app_id(self, app_id: impl Into<String>) -> Self {
        Self {
            app_id: Some(app_id.into()),
            ..self
        }
    }

    /// These options with the window opening where `geometry` says, as an
    /// app saved it when the window last closed: at its size, maximized if
    /// it was, and at its position while that is still on a display (the
    /// system places a window saved on a display since unplugged).
    pub fn with_geometry(self, geometry: WindowGeometry) -> Self {
        Self {
            maximized: geometry.maximized,
            position: geometry.position,
            size: geometry.size,
            ..self
        }
    }

    /// These options with the window stacked as `level` says.
    pub fn with_level(self, level: WindowLevel) -> Self {
        Self { level, ..self }
    }

    /// These options with the window's outer top left corner at
    /// `position` on the desktop, where the window system lets apps place
    /// windows (not Wayland) and while a display holds it.
    pub fn with_position(self, position: Position) -> Self {
        Self {
            position: Some(position),
            ..self
        }
    }

    /// These options with the window taking the keyboard as it opens
    /// (`true`, the default) or opening without it, behind the window the
    /// user is in, as test and benchmark runs open theirs so they never
    /// pull the focus away. See the module docs for which window systems
    /// honor it. The window still takes the keyboard when the user clicks
    /// it, or the app asks with
    /// [`EventCx::focus_window`](crate::EventCx::focus_window).
    pub fn with_active(self, active: bool) -> Self {
        Self { active, ..self }
    }

    /// Whether the window takes the keyboard as it opens.
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// These options with the window listed in the task bar (`true`, the
    /// default) or left off it, as a popup is. See the module docs for
    /// which window systems honor it.
    pub fn with_taskbar(self, taskbar: bool) -> Self {
        Self { taskbar, ..self }
    }

    /// These options keeping at most `bytes` of picture textures (images,
    /// SVG documents, and the pages or covers an app draws as images) on
    /// the GPU for the window, rather than 256 MiB: more for an app that
    /// pages back and forth through large pictures, less for a small tool
    /// window. Past the budget the textures drawn least recently are let
    /// go and uploaded again when next drawn; a frame that needs more than
    /// the budget keeps all it draws.
    pub fn with_texture_budget(self, bytes: usize) -> Self {
        Self {
            texture_budget: bytes,
            ..self
        }
    }

    /// These options with a frameless window's corners rounded, as modern
    /// desktops round their windows: by the system itself on macOS (the
    /// window keeps a native frame whose title bar is hidden under the
    /// app's own, so its corners and shadow are the system's) and on
    /// Windows 11 (which rounds by its own radius), and by `radius` logical
    /// pixels elsewhere. Windows 10 and a maximized window keep square
    /// corners, as does X11 with no compositing manager running, where
    /// cut-out corners would show black. Only a [`Decorations::Frameless`]
    /// window is rounded; a system frame rounds itself. A frameless window is rounded by 8
    /// logical pixels unless this or [`WindowOptions::with_square_corners`]
    /// says otherwise.
    pub fn with_rounded_corners(self, radius: u16) -> Self {
        Self {
            rounded_corners: Some(radius),
            ..self
        }
    }

    /// These options with a frameless window's corners left square, so
    /// misty needs no transparency to cut them out.
    pub fn with_square_corners(self) -> Self {
        Self {
            rounded_corners: None,
            ..self
        }
    }

    /// These options with what the app leaves transparent showing the
    /// desktop behind (`true`): the color given to
    /// [`Frame::clear`](crate::Frame::clear) and anything drawn over it
    /// keep their alpha. Where the GPU surface cannot composite with
    /// alpha, the window stays opaque.
    pub fn with_transparent(self, transparent: bool) -> Self {
        Self {
            transparent,
            ..self
        }
    }

    /// These options with the window resizable down to `min_size` and no
    /// smaller. [`EventCx::set_min_size`](crate::EventCx::set_min_size)
    /// changes it later.
    pub fn with_min_size(self, min_size: Size) -> Self {
        Self {
            min_size: Some(min_size),
            ..self
        }
    }

    /// These options with the window resizable up to `max_size` and no
    /// larger. [`EventCx::set_max_size`](crate::EventCx::set_max_size)
    /// changes it later.
    pub fn with_max_size(self, max_size: Size) -> Self {
        Self {
            max_size: Some(max_size),
            ..self
        }
    }

    /// These options with the user able to resize and maximize the window
    /// (`true`, the default), or not, as suits a small dialog whose content
    /// has one size. The app still can, with
    /// [`EventCx::resize_window`](crate::EventCx::resize_window), and
    /// [`EventCx::set_resizable`](crate::EventCx::set_resizable) changes
    /// this later.
    pub fn with_resizable(self, resizable: bool) -> Self {
        Self { resizable, ..self }
    }

    /// These options with the window belonging to `parent`, as a tool
    /// window or a settings window does: it stays above its parent, has no
    /// task bar entry of its own, and closes when its parent does. The
    /// user can use both. See the module docs for which window systems
    /// honor what.
    pub fn with_parent(self, parent: WindowId) -> Self {
        Self {
            parent: Some(Parent {
                is_blocked: false,
                window: parent.0,
            }),
            ..self
        }
    }

    /// These options with the window belonging to `parent` as
    /// [`WindowOptions::with_parent`] has it, and to be answered first: until
    /// it closes, `parent` takes no presses, keys, or drops, cannot be
    /// closed by the user, and turns them to this window instead. For a
    /// question inside one window, a [`Dialog`](crate::widgets::Dialog)
    /// needs no window of its own.
    pub fn with_modal_parent(self, parent: WindowId) -> Self {
        Self {
            parent: Some(Parent {
                is_blocked: true,
                window: parent.0,
            }),
            ..self
        }
    }

    /// The window this one belongs to.
    pub(crate) fn parent(&self) -> Option<Parent> {
        self.parent
    }

    /// The sizes the user may give the window.
    pub(crate) fn limits(&self) -> SizeLimits {
        SizeLimits {
            max: self.max_size.map(Size::to_logical),
            min: self.min_size.map(Size::to_logical),
            resizable: self.resizable,
        }
    }

    /// These options with the window shown as `show` says.
    pub fn with_show(self, show: ShowPolicy) -> Self {
        Self { show, ..self }
    }

    /// These options with the window opening at `size`.
    pub fn with_size(self, size: Size) -> Self {
        Self { size, ..self }
    }

    /// The most bytes of picture textures the window keeps on the GPU.
    pub(crate) fn texture_budget(&self) -> usize {
        self.texture_budget
    }

    /// The font text is drawn in.
    pub(crate) fn font(&self) -> &Font {
        &self.font
    }

    /// The font proportional text is drawn in.
    pub(crate) fn ui_font(&self) -> &UiFont {
        &self.ui_font
    }

    /// The window's title.
    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    /// When the window becomes visible.
    pub(crate) fn show(&self) -> ShowPolicy {
        self.show
    }

    /// The size the window opens at.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// Whether what the app leaves transparent shows the desktop behind:
    /// asked for, or needed for the corners misty rounds itself.
    pub(crate) fn transparent(&self) -> bool {
        self.transparent || self.drawn_corner_radius().is_some()
    }

    /// Whether the window has no system frame.
    pub(crate) fn is_frameless(&self) -> bool {
        matches!(self.decorations, Decorations::Frameless)
    }

    /// The radius misty rounds the window's corners by itself, in logical
    /// pixels: a frameless window's, on the platforms whose systems do not
    /// round it; `None` for square corners or a system that rounds them.
    pub(crate) fn drawn_corner_radius(&self) -> Option<u16> {
        let system_rounds = cfg!(any(target_os = "macos", target_os = "windows"));
        self.rounded_corners
            .filter(|_| self.is_frameless() && !system_rounds)
    }

    /// The attributes this window opens with: always hidden, since the
    /// accessibility adapter must be made before a window first shows; the
    /// runtime shows it as [`WindowOptions::show`] says. A position is
    /// kept only while it lies on one of `displays`.
    pub(crate) fn window_attributes(&self, displays: &[DisplayInfo]) -> WindowAttributes {
        WindowAttributes {
            active: self.active,
            always_on_top: self.level.is_on_top(),
            app_id: self.app_id.clone(),
            decorations: match self.decorations {
                Decorations::Frameless => false,
                Decorations::System => true,
            },
            icon: self.icon.as_ref().map(icon_pixels),
            limits: self.limits(),
            maximized: self.maximized,
            option_as_alt: self.option_as_alt.keys(),
            parent: self.parent,
            position: self
                .position
                .filter(|position| position.is_on(displays))
                .map(|position| LogicalPosition::new(position.x, position.y)),
            rounded: self.rounded_corners.is_some(),
            size: self.limits().hold(self.size.to_logical()),
            taskbar: self.taskbar && self.parent.is_none(),
            title: self.title.clone(),
            transparent: self.transparent(),
        }
    }
}

// ========================================================================
// WindowLevel Implementations
// ========================================================================

impl WindowLevel {
    /// Whether the window stays above the others.
    pub(crate) fn is_on_top(self) -> bool {
        match self {
            Self::AlwaysOnTop => true,
            Self::Normal => false,
        }
    }
}

// ========================================================================
// OptionAsAlt Implementations
// ========================================================================

impl OptionAsAlt {
    /// These keys as the window layer names them.
    pub(crate) fn keys(self) -> window::OptionAsAlt {
        match self {
            Self::Both => window::OptionAsAlt::Both,
            Self::Left => window::OptionAsAlt::Left,
            Self::None => window::OptionAsAlt::None,
            Self::Right => window::OptionAsAlt::Right,
        }
    }
}

// ========================================================================
// Position Implementations
// ========================================================================

impl Position {
    /// The point `x`, `y` logical pixels from the desktop's top left.
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// Whether this position lies on one of `displays`.
    fn is_on(self, displays: &[DisplayInfo]) -> bool {
        let is_within = |at: i32, start: i32, length: u32| {
            at.checked_sub(start)
                .and_then(|past| u32::try_from(past).ok())
                .is_some_and(|past| past < length)
        };
        displays.iter().any(|display| {
            is_within(self.x, display.position.x, display.size.width)
                && is_within(self.y, display.position.y, display.size.height)
        })
    }
}

// ========================================================================
// Size Implementations
// ========================================================================

impl Size {
    /// A size `width` by `height` logical pixels.
    pub const fn new(width: u32, height: u32) -> Self {
        Self { height, width }
    }

    /// This size as the window layer takes it.
    pub(crate) fn to_logical(self) -> LogicalSize<u32> {
        LogicalSize::new(self.width, self.height)
    }
}

// ========================================================================
// WindowGeometry Implementations
// ========================================================================

impl Display for WindowGeometry {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if let Some(position) = self.position {
            write!(f, "{}{POSITION_SEPARATOR}{} ", position.x, position.y)?;
        }
        write!(f, "{}{SIZE_SEPARATOR}{}", self.size.width, self.size.height)?;
        if self.maximized {
            write!(f, " {MAXIMIZED_WORD}")?;
        }
        Ok(())
    }
}

impl FromStr for WindowGeometry {
    type Err = GeometryError;

    /// Reads the text form [`WindowGeometry`] describes, spaces around it
    /// allowed.
    fn from_str(text: &str) -> Result<Self, GeometryError> {
        let malformed = || GeometryError::Malformed(text.to_owned());
        let mut words: Vec<&str> = text.split_whitespace().collect();
        let maximized = words.last() == Some(&MAXIMIZED_WORD);
        if maximized {
            words.pop();
        }
        let (position, size) = match words.as_slice() {
            [size] => (None, *size),
            [position, size] => (Some(*position), *size),
            _ => return Err(malformed()),
        };
        let position = match position {
            Some(position) => {
                let (x, y) = position
                    .split_once(POSITION_SEPARATOR)
                    .ok_or_else(malformed)?;
                let x = x.parse().map_err(|_| malformed())?;
                let y = y.parse().map_err(|_| malformed())?;
                Some(Position::new(x, y))
            }
            None => None,
        };
        let (width, height) = size.split_once(SIZE_SEPARATOR).ok_or_else(malformed)?;
        let width: u32 = width.parse().map_err(|_| malformed())?;
        let height: u32 = height.parse().map_err(|_| malformed())?;
        if width == 0 || height == 0 {
            return Err(GeometryError::ZeroSize(size.to_owned()));
        }
        Ok(Self {
            maximized,
            position,
            size: Size::new(width, height),
        })
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The displays `event_loop` knows of now.
pub(crate) fn displays(event_loop: ActiveLoop<'_>) -> Vec<DisplayInfo> {
    event_loop
        .monitors()
        .into_iter()
        .map(|monitor| {
            let position = monitor.position.to_logical(monitor.scale_factor);
            let size = monitor.size.to_logical(monitor.scale_factor);
            DisplayInfo {
                position: Position::new(position.x, position.y),
                scale_factor: monitor.scale_factor,
                size: Size::new(size.width, size.height),
            }
        })
        .collect()
}

/// `image` as the window layer takes an icon.
pub(crate) fn icon_pixels(image: &Image) -> IconPixels {
    IconPixels {
        height: image.height(),
        rgba: image.pixels().to_vec(),
        width: image.width(),
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// A display at `position`, `size` large.
    fn display(position: (i32, i32), size: (u32, u32)) -> DisplayInfo {
        DisplayInfo {
            position: Position::new(position.0, position.1),
            scale_factor: 1.0,
            size: Size::new(size.0, size.1),
        }
    }

    #[test]
    fn test_a_window_opens_within_its_limits_and_a_child_is_on_no_task_bar() {
        let parent = WindowId(window::WindowId::from(7));
        let attributes = WindowOptions::new("t")
            .with_size(Size::new(900, 20))
            .with_min_size(Size::new(100, 80))
            .with_max_size(Size::new(300, 200))
            .with_modal_parent(parent)
            .window_attributes(&[]);
        assert_eq!(attributes.size, LogicalSize::new(300, 80));
        assert!(!attributes.taskbar);
        let expected = Parent {
            is_blocked: true,
            window: parent.0,
        };
        assert_eq!(attributes.parent, Some(expected));
    }

    #[test]
    fn test_the_texture_budget_is_256_mib_unless_set() {
        assert_eq!(WindowOptions::new("t").texture_budget(), 256 * 1024 * 1024);
        let options = WindowOptions::new("t").with_texture_budget(1 << 30);
        assert_eq!(options.texture_budget(), 1 << 30);
    }

    #[test]
    fn test_a_window_is_system_framed_by_default() {
        let attributes = WindowOptions::new("t").window_attributes(&[]);
        assert!(attributes.decorations);
    }

    #[test]
    fn test_a_frameless_window_asks_for_no_system_frame() {
        let attributes = WindowOptions::new("t")
            .with_decorations(Decorations::Frameless)
            .window_attributes(&[]);
        assert!(!attributes.decorations);
        assert!(attributes.rounded, "the system rounds it where it can");
    }

    #[test]
    fn test_an_icon_reaches_the_window_system_and_none_is_its_default() {
        assert!(
            WindowOptions::new("t")
                .window_attributes(&[])
                .icon
                .is_none()
        );
        let icon = Image::from_rgba(2, 2, vec![u8::MAX; 16]).expect("an image");
        let attributes = WindowOptions::new("t")
            .with_icon(icon)
            .window_attributes(&[]);
        assert!(attributes.icon.is_some());
    }

    #[test]
    fn test_popup_options_reach_the_window_system() {
        let attributes = WindowOptions::new("t")
            .with_level(WindowLevel::AlwaysOnTop)
            .with_transparent(true)
            .with_position(Position::new(100, 100))
            .window_attributes(&[display((0, 0), (1920, 1080))]);
        assert!(attributes.always_on_top);
        assert!(attributes.transparent);
        assert!(attributes.position.is_some());
        let plain = WindowOptions::new("t").window_attributes(&[]);
        assert!(!plain.always_on_top);
        assert!(!plain.transparent);
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[test]
    fn test_a_frameless_window_is_rounded_unless_asked_for_square_corners() {
        let frameless = WindowOptions::new("t").with_decorations(Decorations::Frameless);
        assert_eq!(frameless.drawn_corner_radius(), Some(DEFAULT_CORNER_RADIUS));
        assert!(frameless.transparent(), "to cut the corners out");
        let square = frameless.with_square_corners();
        assert_eq!(square.drawn_corner_radius(), None);
        assert!(!square.transparent());
        assert_eq!(WindowOptions::new("t").drawn_corner_radius(), None);
    }

    #[test]
    fn test_an_app_id_is_kept_for_the_desktop_and_none_by_default() {
        let named = WindowOptions::new("t").with_app_id("frontier");
        let attributes = named.window_attributes(&[]);
        assert_eq!(attributes.app_id.as_deref(), Some("frontier"));
        assert_eq!(WindowOptions::new("t").app_id, None);
    }

    #[test]
    fn test_a_window_opened_inactive_asks_for_no_focus() {
        let options = WindowOptions::new("t").with_active(false);
        assert!(!options.window_attributes(&[]).active);
        assert!(!options.is_active());
        assert!(WindowOptions::new("t").window_attributes(&[]).active);
    }

    #[test]
    fn test_geometry_text_round_trips_with_and_without_position_and_maximized() {
        for text in ["120,80 1280x720", "-1920,0 800x600 maximized", "1280x720"] {
            let geometry: WindowGeometry = text.parse().expect(text);
            assert_eq!(geometry.to_string(), text);
        }
        let spaced: WindowGeometry = "  10,20   300x200  maximized ".parse().expect("spaced");
        assert_eq!(
            spaced,
            WindowGeometry {
                maximized: true,
                position: Some(Position::new(10, 20)),
                size: Size::new(300, 200),
            }
        );
    }

    #[test]
    fn test_bad_geometry_text_says_which_form_to_write() {
        for text in [
            "",
            "maximized",
            "1280",
            "a,b 10x10",
            "10,20 30x40 50x60",
            "10 20x30",
        ] {
            assert_eq!(
                text.parse::<WindowGeometry>(),
                Err(GeometryError::Malformed(text.to_owned())),
                "{text:?}"
            );
        }
        let error = "0x720".parse::<WindowGeometry>().expect_err("no width");
        assert_eq!(error, GeometryError::ZeroSize("0x720".to_owned()));
        let message = "1280"
            .parse::<WindowGeometry>()
            .expect_err("bad")
            .to_string();
        assert!(message.contains("`120,80 1280x720`"), "{message}");
    }

    #[test]
    fn test_a_saved_position_is_kept_only_while_a_display_holds_it() {
        let displays = [
            display((0, 0), (1920, 1080)),
            display((1920, -200), (1920, 1080)),
        ];
        assert!(Position::new(100, 100).is_on(&displays));
        assert!(
            Position::new(2000, -100).is_on(&displays),
            "on the second display, higher up"
        );
        assert!(
            !Position::new(-500, 100).is_on(&displays),
            "a display since unplugged"
        );
        let geometry = WindowGeometry {
            maximized: true,
            position: Some(Position::new(-500, 100)),
            size: Size::new(800, 600),
        };
        let attributes = WindowOptions::new("t")
            .with_geometry(geometry)
            .window_attributes(&displays);
        assert_eq!(attributes.position, None, "left to the system");
        assert!(attributes.maximized);
        let kept = WindowOptions::new("t")
            .with_geometry(WindowGeometry {
                position: Some(Position::new(100, 100)),
                ..geometry
            })
            .window_attributes(&displays);
        assert!(kept.position.is_some());
    }
}
