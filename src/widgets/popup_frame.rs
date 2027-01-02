//! [`PopupFrame`]: the frame every popup is laid out and drawn in, so no
//! popup places a part of its own frame. It says where the box goes (hung
//! from an anchor, centered in the window or in a rect, docked along a
//! rect's bottom, or filling a rect), the size the user gave it and how
//! far they moved it; lays out the parts of the box ([`FrameParts`]: the
//! header strip, its close button, the resize grip, the content under the
//! header); and draws the header ([`draw_frame_header`]): its fill, the
//! line under it, the close button, a count at the right, and the title.
//! What a popup shows (a picker's rows, a gallery's tiles) goes in the
//! content the frame leaves, its search field where [`Popup::field_rect`]
//! puts it.

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::color::Rgb;
use super::super::base::geometry::{Point, Rect};
use super::super::base::look::{Interaction, Role};
use super::super::base::styled::{Span, StyledText, TextColor, TextSize};
use super::super::base::theme::{
    ControlSize, POPUP_TITLE_PAD_Y, POPUP_TITLE_SCALE, Shape, Theme, ThemeToken,
};
use super::super::input::event::Input;
use super::super::render::icon::{Icon, logical};
use super::super::render::paragraph::Paragraph;
use super::close_button::{CloseButton, CloseButtonResponse};
use super::label::draw_styled_label;
use super::popup::{
    Popup, PopupSide, fill_header_strip, fill_popup_header, popup_close_rect, popup_title_inset,
};

// ========================================================================
// Constants
// ========================================================================

/// How far down the window a popup sized by its content sits, as a share
/// How wide a popup placed in the window is unless the app says otherwise,
/// in text units: a picker's list, a paged popup.
pub(crate) const WINDOW_POPUP_WIDTH_SPACES: f32 = 72.0;

/// How many lines of rows a picker placed in the window shows unless the
/// app says otherwise; a paged popup's page is as tall as they and the
/// query take.
pub(crate) const WINDOW_POPUP_ROWS: usize = 12;

/// of the window's height: near the top, where its rows grow down from.
const TOP_SHARE: f32 = 0.12;

/// The side of the resize grip at the box's bottom right corner, in
/// logical pixels.
const GRIP: f32 = 16.0;

/// The thickness of the line under the header, in logical pixels.
const HEADER_LINE: f32 = 1.0;

// ========================================================================
// Data Structures
// ========================================================================

/// Where a popup goes in the window, unless it hangs from an anchor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PopupPlacement {
    /// Centered in this rect: a list an app's pane asked for, over the
    /// pane.
    CenteredIn(Rect),
    /// Along the bottom of this rect, across its width: a live picker over
    /// the pane whose view it moves, which stays in sight above it.
    DockedBottom(Rect),
    /// Filling this rect: a list taking the place of the box it opened
    /// from, such as an action menu's.
    Filling(Rect),
    /// Centered near the top of the window over a dimmed backdrop (the
    /// default).
    #[default]
    Window,
}

/// Where a popup's box goes and how the user changed it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PopupFrame {
    /// The rect it hangs from as a menu, or `None` for one placed as
    /// `placement` says.
    pub anchor: Option<Rect>,
    /// How far the user moved it from where it was placed.
    pub offset: Point,
    /// Where it goes, unless it hangs from an anchor.
    pub placement: PopupPlacement,
    /// Its share (0 to 1) of the window across and down, for a popup
    /// placed in the window and sized by it rather than by its content.
    pub share: Option<(f32, f32)>,
    /// The size the user gave it, if they resized it.
    pub size: Option<(f32, f32)>,
}

/// The parts of a popup's box, as [`PopupFrame::parts`] lays them out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameParts {
    /// The header's close button, for a popup the user may close.
    pub close: Option<Rect>,
    /// The inside of the box, past its inset, which the header spans the
    /// top of and the content takes the rest of.
    pub content: Rect,
    /// The resize grip at the bottom right corner, for a popup the user
    /// may resize.
    pub grip: Option<Rect>,
    /// The whole box, border included.
    pub popup: Rect,
    /// The header strip, across the top just inside the border.
    pub strip: Rect,
}

/// A popup's header as a control, for a panel built of elements: as tall
/// as every popup's ([`frame_header_height`]), drawn by
/// [`draw_frame_header`], its close button the one control in it.
#[derive(Clone, Debug, Default)]
pub(crate) struct FrameHeaderBar {
    /// Its close button, while the panel can be closed.
    close: Option<CloseButton>,
    /// Where its close button was drawn last, once it was.
    close_at: Option<Rect>,
    /// Whether a line sets it off from what is under it.
    line: bool,
    /// Whether it is its close button alone, on a header drawn under it.
    on_band: bool,
    /// What it says.
    title: String,
}

/// What a [`FrameHeaderBar`] shows.
pub(crate) struct FrameHeaderProps<'a> {
    /// Whether it has a close button.
    pub(crate) closable: bool,
    /// Whether a line sets it off from what is under it.
    pub(crate) line: bool,
    /// Whether it is its close button alone, on a header drawn under it
    /// ([`draw_header_band`]).
    pub(crate) on_band: bool,
    /// What it says.
    pub(crate) title: &'a str,
}

/// What a popup's header shows, for [`draw_frame_header`].
pub struct FrameHeader<'a> {
    /// Whether the pointer is over the close button.
    pub close_lit: bool,
    /// What it counts, at its right, before the close button.
    pub count: Option<StyledText>,
    /// How tall a line of the count is, in the label font.
    pub count_line: f32,
    /// Optional fill for the header strip, overriding the theme's default.
    pub fill: Option<Rgb>,
    /// Whether a line sets the header off from the content under it.
    pub line: bool,
    /// How far in from the strip's ends the title and count stand.
    pub pad: f32,
    /// Where the count ends without a close button: the strip's right end
    /// less the pad, unless the popup says.
    pub right: Option<f32>,
    /// The title, at its left.
    pub title: &'a Paragraph,
}

// ========================================================================
// PopupFrame Implementations
// ========================================================================

impl PopupFrame {
    /// The size of the box in `area` before the user's: a share of it for
    /// a window popup given one, else `natural`, what its content takes.
    pub fn sized(&self, area: Rect, natural: (f32, f32)) -> (f32, f32) {
        match (self.anchor, self.placement, self.share) {
            (None, PopupPlacement::Window, Some((across, down))) => {
                ((area.width * across).round(), (area.height * down).round())
            }
            _ => natural,
        }
    }

    /// Where a box `(width, height)` goes in `area` as it is placed, before
    /// the user's size and move: under its anchor; in the window, no bigger
    /// than it, centered across and near the top (higher where it would not
    /// fit under that), or in the middle when sized by a share;
    /// centered in a rect, no bigger than it; along a rect's bottom across
    /// its width; or filling a rect.
    pub fn placed(&self, area: Rect, (width, height): (f32, f32)) -> Rect {
        if let Some(anchor) = self.anchor {
            return Popup::new(anchor, width, height, PopupSide::Below, area).rect();
        }
        match self.placement {
            PopupPlacement::Window => {
                let (width, height) = (width.min(area.width), height.min(area.height));
                let x = (area.x + (area.width - width) / 2.0).round();
                let y = match self.share {
                    Some(_) => (area.y + (area.height - height) / 2.0).round(),
                    None => (area.y + area.height * TOP_SHARE).round(),
                };
                // Up from there where the window is too short for it.
                let lowest = area.y + area.height - height;
                Rect::new(x, y.min(lowest), width, height)
            }
            PopupPlacement::CenteredIn(pane) => {
                let (width, height) = (width.min(pane.width), height.min(pane.height));
                let x = (pane.x + (pane.width - width) / 2.0).round();
                let y = (pane.y + (pane.height - height) / 2.0).round();
                Rect::new(x, y, width, height)
            }
            PopupPlacement::DockedBottom(pane) => {
                let height = height.min(pane.height);
                Rect::new(pane.x, pane.y + pane.height - height, pane.width, height)
            }
            PopupPlacement::Filling(rect) => rect,
        }
    }

    /// Where [`PopupFrame::placed`] puts the box, or outside the window for
    /// one hung from an anchor that the window has no room for.
    pub(crate) fn placed_by(&self, frame: &Frame, area: Rect, size: (f32, f32)) -> Rect {
        match self.anchor {
            Some(anchor) => Popup::placed(frame, anchor, size, PopupSide::Below, area).rect(),
            None => self.placed(area, size),
        }
    }

    /// The box `placed` as the user left it: their size, if they gave one,
    /// moved by their offset.
    pub fn moved(&self, placed: Rect) -> Rect {
        let (width, height) = self.size.unwrap_or((placed.width, placed.height));
        Rect::new(
            placed.x + self.offset.x,
            placed.y + self.offset.y,
            width,
            height,
        )
    }

    /// What the box stays inside when it grows to fit its content whole:
    /// the window or the rect it is centered in. `None` for one hung from
    /// an anchor, docked, or filling a rect, which keeps its height.
    pub fn bound(&self, area: Rect) -> Option<Rect> {
        if self.anchor.is_some() {
            return None;
        }
        match self.placement {
            PopupPlacement::CenteredIn(pane) => Some(pane),
            PopupPlacement::Window => Some(area),
            PopupPlacement::DockedBottom(_) | PopupPlacement::Filling(_) => None,
        }
    }

    /// Whether a refit keeps the box's middle where it was: one sized by a
    /// share the user has not resized.
    pub fn centered(&self) -> bool {
        self.share.is_some() && self.size.is_none()
    }

    /// Whether a dimmed backdrop goes under the box: one in the window, not
    /// hung from an anchor.
    pub fn backdrop(&self) -> bool {
        self.anchor.is_none() && self.placement == PopupPlacement::Window
    }

    /// The parts of the box `popup` in a box of `shape` on a display scaled
    /// by `scale_factor`, under a header `header_height` tall: a popup hung
    /// from an anchor, as a menu, has no close button and no grip.
    pub fn parts(
        &self,
        popup: Rect,
        shape: &Shape,
        scale_factor: f64,
        header_height: f32,
    ) -> FrameParts {
        let frame = Popup::with_rect(popup);
        let strip = frame.header_strip(shape, scale_factor, header_height);
        let line = logical(HEADER_LINE, scale_factor);
        let placed = self.anchor.is_none();
        let grip_side = logical(GRIP, scale_factor);
        FrameParts {
            close: placed.then(|| popup_close_rect(strip, line, scale_factor)),
            content: frame.content(shape, scale_factor),
            grip: placed.then(|| {
                Rect::new(
                    popup.x + popup.width - grip_side,
                    popup.y + popup.height - grip_side,
                    grip_side,
                    grip_side,
                )
            }),
            popup,
            strip,
        }
    }
}

// ========================================================================
// FrameHeader Implementations
// ========================================================================

impl<'a> FrameHeader<'a> {
    /// The header every popup has, titled `title` (see [`frame_title`]),
    /// drawn in `frame` with `theme`: the title in from the left as every
    /// popup's is, a line under it, no count, the close button unlit.
    pub fn new(frame: &Frame, theme: &Theme, title: &'a Paragraph) -> Self {
        Self {
            close_lit: false,
            count: None,
            count_line: MeasureCx::new(frame, theme).label_line,
            fill: None,
            line: true,
            pad: popup_title_inset(frame, theme),
            right: None,
            title,
        }
    }
}

// ========================================================================
// FrameHeaderBar Implementations
// ========================================================================

impl FrameHeaderBar {
    /// Describes its close button, if it has one, to screen readers as
    /// `id`.
    pub(crate) fn access(&self, frame: &mut Frame, id: FocusId) {
        if let Some(close) = &self.close {
            close.access(frame, id);
        }
    }

    /// Where its close button was drawn last; `None` before then, or with
    /// none.
    pub(crate) fn close_at(&self) -> Option<Rect> {
        self.close.as_ref().and(self.close_at)
    }

    /// Does what a screen reader's `action` on its close button asks.
    pub(crate) fn access_action(
        &mut self,
        id: FocusId,
        action: AccessAction,
    ) -> CloseButtonResponse {
        match &mut self.close {
            Some(close) => close.access_action(id, action),
            None => CloseButtonResponse::Ignored,
        }
    }
}

impl Widget for FrameHeaderBar {
    type Output = Rect;
    type Response = CloseButtonResponse;

    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> CloseButtonResponse {
        match &mut self.close {
            Some(close) => close.handle(input, cx),
            None => CloseButtonResponse::Ignored,
        }
    }

    /// Draws the header across `area`, its close button where every
    /// popup's goes.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        let scale_factor = frame.scale_factor();
        let line = logical(HEADER_LINE, scale_factor);
        let close = self
            .close
            .is_some()
            .then(|| popup_close_rect(area, line, scale_factor));
        if !self.on_band {
            let title = frame_title(&self.title, theme);
            let parts = FrameParts {
                popup: area,
                strip: area,
                ..FrameParts::default()
            };
            let header = FrameHeader {
                close_lit: false,
                count: None,
                count_line: 0.0,
                fill: None,
                line: self.line,
                pad: popup_title_inset(frame, theme),
                right: close.map(|close| close.x),
                title: &title,
            };
            draw_frame_header(frame, theme, &parts, &header);
        }
        if let (Some(button), Some(rect)) = (&mut self.close, close) {
            button.draw(frame, rect, theme);
        }
        self.close_at = close;
        area
    }

    fn set_focused(&mut self, focused: bool) {
        if let Some(close) = &mut self.close {
            close.set_focused(focused);
        }
    }
}

impl Control for FrameHeaderBar {
    type Props<'a> = FrameHeaderProps<'a>;
    type Value = ();

    fn sync(&mut self, props: FrameHeaderProps<'_>) {
        if self.title != props.title {
            self.title = props.title.to_owned();
        }
        self.line = props.line;
        self.on_band = props.on_band;
        match (props.closable, self.close.is_some()) {
            (true, false) => self.close = Some(CloseButton::default()),
            (false, true) => self.close = None,
            _ => {}
        }
    }

    fn measure(&self, _width: f32, cx: &MeasureCx) -> f32 {
        frame_header_height(cx)
    }

    /// A press of its close button, for the app to close the panel.
    fn changed(&self, response: CloseButtonResponse) -> Option<()> {
        (response == CloseButtonResponse::Pressed).then_some(())
    }
}

// ========================================================================
// Functions
// ========================================================================

/// How tall every popup's header is, for controls measured in `cx`: a
/// regular control's height, the close button's, or a line of its title
/// and the room above and below it, whichever is taller. One rule, so a
/// picker's heading and a panel's header are always one height.
pub fn frame_header_height(cx: &MeasureCx) -> f32 {
    let title = cx.label_line + 2.0 * logical(POPUP_TITLE_PAD_Y, cx.scale_factor);
    cx.control_height(ControlSize::Regular).max(title.ceil())
}

/// A popup's title `title` as its header shows it, in `theme`: in the text
/// color, emphasized as the theme says.
pub fn frame_title(title: &str, theme: &Theme) -> Paragraph {
    Paragraph::new().with(
        Span::new(title, TextColor::Token(ThemeToken::Foreground))
            .emphasized(theme.emphasis)
            .size(TextSize::Scale(POPUP_TITLE_SCALE)),
    )
}

/// Draws a header's band across `strip` in `theme`, for the parts a header
/// holds to sit on: the color bars have, and a line along its bottom if
/// `line`.
pub(crate) fn draw_header_band(frame: &mut Frame, theme: &Theme, strip: Rect, line: bool) {
    frame.fill_rect(strip, theme.surface);
    if line {
        draw_header_line(frame, theme, strip);
    }
}

/// Draws the line along the bottom of a header's `strip`.
fn draw_header_line(frame: &mut Frame, theme: &Theme, strip: Rect) {
    let line = logical(HEADER_LINE, frame.scale_factor());
    frame.fill_rect(
        Rect::new(strip.x, strip.y + strip.height - line, strip.width, line),
        theme.border,
    );
}

/// Draws the header `header` on `parts`' strip in `theme`: its fill, the
/// line under it when asked, the close button (lit under the pointer), the
/// count at the right before it, and the title at the left, cut short of
/// the count; each centered on the strip above the line. Draw it in the
/// layer its box is in: inside [`Frame::overlay`] for a [`Popup`], whose box
/// is drawn there, or the box covers it.
pub fn draw_frame_header(
    frame: &mut Frame,
    theme: &Theme,
    parts: &FrameParts,
    header: &FrameHeader,
) {
    let strip = parts.strip;
    let scale_factor = frame.scale_factor();
    let line = logical(HEADER_LINE, scale_factor);
    match header.fill {
        Some(fill) => fill_header_strip(frame, theme, strip, fill),
        None => fill_popup_header(frame, theme, strip),
    }
    if header.line {
        draw_header_line(frame, theme, strip);
    }
    if let Some(close) = parts.close {
        let state = Interaction {
            hover: f32::from(u8::from(header.close_lit)),
            ..Interaction::default()
        };
        frame.draw_look(close, &theme.look(Role::Quiet, state, scale_factor));
        frame.draw_button_icon(Icon::Close, close, theme.foreground);
    }
    let inner_height = (strip.height - line).max(0.0);
    let right_edge = match (parts.close, header.right) {
        (Some(close), _) => close.x - header.pad,
        (None, Some(right)) => right,
        (None, None) => strip.x + strip.width - header.pad,
    };
    let count_x = match &header.count {
        Some(count) => {
            let width = super::label::styled_label_width(frame, theme, count);
            let height = header.count_line;
            let x = (right_edge - width).max(strip.x);
            let y = (strip.y + (inner_height - height) / 2.0).round();
            let room = Rect::new(
                strip.x,
                strip.y,
                (right_edge - strip.x).max(0.0),
                inner_height,
            );
            draw_styled_label(frame, theme, count, Point::new(x, y), room);
            x
        }
        None => right_edge,
    };
    let title = header.title;
    let title_width = frame.paragraph_width(title).ceil() + 1.0;
    let title_height = frame.measure_paragraph(title, title_width);
    let title_x = strip.x + header.pad;
    let title_y = (strip.y + (inner_height - title_height) / 2.0).round();
    let title_end = (count_x - header.pad).max(title_x);
    let room = Rect::new(strip.x, strip.y, title_end - strip.x, inner_height);
    frame.clipped(room, |frame| {
        frame.draw_paragraph(
            title,
            Rect::new(title_x, title_y, title_width, title_height),
            theme,
        );
    });
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;

    const AREA: Rect = Rect {
        height: 600.0,
        width: 800.0,
        x: 0.0,
        y: 0.0,
    };

    /// A header across a box at (100, 50) of 300 by 200, its strip `height`
    /// tall, drawn in `theme` with its close button lit if `lit`: the parts
    /// laid out, and every box drawn, in both layers.
    fn drawn_header(theme: &Theme, lit: bool) -> (FrameParts, Vec<(Rect, crate::Rgba)>) {
        let mut frame = crate::app::offscreen::plain_frame(800, 600);
        let height = frame_header_height(&MeasureCx::new(&frame, theme));
        let popup = Rect::new(100.0, 50.0, 300.0, 200.0);
        let parts = PopupFrame::default().parts(popup, &theme.shape, 1.0, height);
        let title = frame_title("Buffers", theme);
        let mut header = FrameHeader::new(&frame, theme, &title);
        header.close_lit = lit;
        draw_frame_header(&mut frame, theme, &parts, &header);
        let quads = frame
            .draw
            .quads()
            .chain(frame.overlay.quads())
            .map(|quad| (quad.rect, quad.color))
            .collect();
        (parts, quads)
    }

    #[test]
    fn test_a_header_is_unfilled_with_a_line_along_its_bottom() {
        let theme = Theme::dark();
        let (parts, quads) = drawn_header(&theme, false);
        let strip = parts.strip;
        let line = Rect::new(strip.x, strip.y + strip.height - 1.0, strip.width, 1.0);
        let border = crate::Rgba::from(theme.border);
        assert!(quads.contains(&(line, border)), "the line: {quads:?}");
        assert!(!quads.iter().any(|(rect, _)| *rect == strip), "no fill");
    }

    #[test]
    fn test_a_theme_asking_for_it_fills_the_header() {
        let theme = Theme {
            filled_headers: true,
            ..Theme::dark().with_grid_look()
        };
        let (parts, quads) = drawn_header(&theme, false);
        assert!(
            quads.iter().any(|(rect, _)| *rect == parts.strip),
            "the strip filled"
        );
    }

    #[test]
    fn test_the_close_button_sits_at_the_strip_s_right_end_lit_only_when_hovered() {
        let theme = Theme::dark();
        let hover = theme
            .look(
                crate::Role::Quiet,
                crate::Interaction {
                    hover: 1.0,
                    ..Default::default()
                },
                1.0,
            )
            .layer
            .expect("lit");
        let (parts, rest) = drawn_header(&theme, false);
        assert!(
            !rest.iter().any(|(_, color)| *color == hover),
            "no light at rest"
        );
        let (strip, close) = (parts.strip, parts.close.expect("a placed box closes"));
        assert!(close.x > strip.x + strip.width / 2.0);
        assert!(close.x + close.width <= strip.x + strip.width);
        assert!(close.y >= strip.y && close.y + close.height <= strip.y + strip.height);
        let (_, lit) = drawn_header(&theme, true);
        assert!(
            lit.iter().any(|(_, color)| *color == hover),
            "lit under the pointer"
        );
    }

    #[test]
    fn test_a_window_popup_sits_near_the_top_or_in_the_middle_by_its_share() {
        let natural = PopupFrame::default();
        let placed = natural.placed(AREA, natural.sized(AREA, (400.0, 200.0)));
        assert_eq!(placed, Rect::new(200.0, 72.0, 400.0, 200.0), "near the top");
        let shared = PopupFrame {
            share: Some((0.5, 0.5)),
            ..PopupFrame::default()
        };
        let placed = shared.placed(AREA, shared.sized(AREA, (100.0, 100.0)));
        assert_eq!(
            placed,
            Rect::new(200.0, 150.0, 400.0, 300.0),
            "in the middle"
        );
        assert!(shared.centered() && shared.backdrop());
    }

    /// Regression: a picker opened in a short window ran past its bottom.
    #[test]
    fn test_a_window_popup_stays_inside_a_window_too_short_for_it() {
        let frame = PopupFrame::default();
        let short = Rect::new(0.0, 0.0, 800.0, 400.0);
        let fits = frame.placed(short, (500.0, 380.0));
        assert_eq!(fits, Rect::new(150.0, 20.0, 500.0, 380.0), "moved up");
        let taller = frame.placed(short, (900.0, 500.0));
        assert_eq!(taller, short, "cut to the window");
    }

    #[test]
    fn test_a_docked_popup_spans_its_pane_s_bottom_and_keeps_its_height() {
        let pane = Rect::new(10.0, 20.0, 300.0, 400.0);
        let docked = PopupFrame {
            placement: PopupPlacement::DockedBottom(pane),
            ..PopupFrame::default()
        };
        let placed = docked.placed(AREA, (100.0, 150.0));
        assert_eq!(placed, Rect::new(10.0, 270.0, 300.0, 150.0));
        assert_eq!(docked.bound(AREA), None, "it never grows");
        assert!(!docked.backdrop());
    }

    #[test]
    fn test_the_user_s_size_and_move_apply_to_the_placed_box() {
        let moved = PopupFrame {
            offset: Point::new(5.0, -5.0),
            size: Some((120.0, 80.0)),
            ..PopupFrame::default()
        };
        let placed = Rect::new(100.0, 100.0, 400.0, 200.0);
        assert_eq!(moved.moved(placed), Rect::new(105.0, 95.0, 120.0, 80.0));
        assert!(!moved.centered(), "resized, it no longer keeps its middle");
    }

    #[test]
    fn test_a_popup_hung_from_an_anchor_has_no_close_button_or_grip() {
        let shape = Theme::dark().shape;
        let menu = PopupFrame {
            anchor: Some(Rect::new(50.0, 50.0, 10.0, 10.0)),
            ..PopupFrame::default()
        };
        let parts = menu.parts(Rect::new(50.0, 60.0, 200.0, 100.0), &shape, 1.0, 32.0);
        assert_eq!((parts.close, parts.grip), (None, None));
        assert_eq!(menu.bound(AREA), None);
        let placed = PopupFrame::default().parts(parts.popup, &shape, 1.0, 32.0);
        assert!(placed.close.is_some() && placed.grip.is_some());
    }

    #[test]
    fn test_a_custom_header_fill_paints_behind_close_without_overpainting_the_body() {
        let theme = Theme {
            filled_headers: false,
            shape: Shape::MODERN,
            ..Theme::dark()
        };
        let popup = Rect::new(20.0, 10.0, 200.0, 120.0);
        let mut parts = FrameParts::default();
        let Some(snapshot) = offscreen::render(240, 150, |frame| {
            let style = theme
                .shape
                .floating_box(theme.background, theme.border, 1.0);
            frame.draw_box(popup, &style);
            let height = frame_header_height(&MeasureCx::new(frame, &theme));
            parts = PopupFrame::default().parts(popup, &theme.shape, 1.0, height);
            let title = Paragraph::new();
            let mut header = FrameHeader::new(frame, &theme, &title);
            header.fill = Some(theme.surface);
            frame.overlay(|frame| draw_frame_header(frame, &theme, &parts, &header));
        }) else {
            return;
        };
        let close = parts.close.expect("placed popup closes");
        snapshot.assert_pixel(close.x + 1.0, close.y + 1.0, theme.surface, "behind close");
        snapshot.assert_pixel(
            parts.strip.x + 10.0,
            parts.strip.y + parts.strip.height + 2.0,
            theme.background,
            "body below header stays untouched",
        );
    }
}
