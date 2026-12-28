//! [`Button`]: a push button showing a label, an icon, or both, in one of
//! four looks ([`ButtonVariant`]): the default filled one, the accent of a
//! primary action, the danger color of a destructive one, or a ghost
//! (flat) button that is filled only under the pointer, as in a toolbar.
//! Made with [`Button::toggle`], it stays pressed in or out, as a
//! view-mode button or an "Aa" match-case switch does; pressed in, it is
//! filled and outlined in the accent, its label in the text color.
//!
//! Keys, while the app says the button is focused: Space or Enter
//! activates it. A left press on it shows it pressed in, and releasing the
//! button over it activates it; released elsewhere, nothing happens, so a
//! press can still be taken back by moving away. The pointer over it lights
//! it. A disabled button is drawn muted and leaves every input alone.
//!
//! A button keeps a tooltip text for the app to show with a
//! [`Tooltip`](crate::widgets::Tooltip): [`Button::tooltip_hover`] says where and
//! what while the pointer is over it.

use std::time::Instant;

use accesskit::{Action, Node, Role as AccessRole};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::box_style::{Border, BoxStyle};
use super::super::base::clock;
use super::super::base::color::{Rgb, Rgba};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::look::{Interaction, Look, Role};
use super::super::base::motion::{DEFAULT_HOVER_FADE, HoverFade};
use super::super::base::theme::{ControlSize, Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::super::render::any_icon::AnyIcon;
use super::super::render::icon::logical;
use super::FOCUS_STROKE;
use super::label::{draw_label, label_space, label_width};

// ========================================================================
// Constants
// ========================================================================

/// The space between a button's icon and its label, in [`label_space`](super::label::label_space) units.
const ICON_GAP_SPACES: f32 = 0.5;

/// How thick the line under a shortcut letter is, in logical pixels.
const SHORTCUT_STROKE: f32 = 1.0;

/// How thick the accent outline of a toggle pressed in is, in logical
/// pixels.
const ACTIVE_STROKE: f32 = 1.0;

// ========================================================================
// Data Structures
// ========================================================================

/// A push button. The app owns it, hands it the window's pointer events
/// (and its keys while it has the focus), and draws it each frame.
#[derive(Clone, Debug)]
pub struct Button {
    /// Whether a toggle button is pressed in, or `None` for a push button.
    active: Option<bool>,
    /// Whether the app schedules its hover fade (see
    /// [`Button::about_to_wait`]); until it does, the hover shows at once.
    animated: bool,
    /// Whether the button uses compact inline padding, as in headers and
    /// toolbars.
    compact: bool,
    /// Whether it takes input; a disabled button is drawn muted.
    enabled: bool,
    /// The light of the pointer over it, fading in and out.
    fade: HoverFade<()>,
    /// Whether the app gave it the keyboard.
    focused: bool,
    /// Whether the pointer is over it.
    hovered: bool,
    /// The icon shown left of the label, if any.
    icon: Option<AnyIcon>,
    /// What it says; empty for an icon-only button.
    label: String,
    /// Where it was drawn last, for the pointer.
    layout: Option<Rect>,
    /// Whether its icon is drawn in the theme's text color whatever its
    /// state, as a tree's button draws it, rather than in its label's.
    neutral_icon: bool,
    /// Whether a left press on it is held.
    pressed: bool,
    /// Whether it lines itself with the accent while it has the keyboard,
    /// as a part of a widget the focus ring does not reach.
    rings_itself: bool,
    /// Optional label color for an inactive ghost button.
    tone: Option<ThemeToken>,
    /// The help shown while the pointer rests on it, if any.
    tooltip: Option<String>,
    /// How it looks.
    variant: ButtonVariant,
}

/// How a [`Button`] (or a toolbar's button) looks.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ButtonVariant {
    /// Filled with the danger color, for an action that destroys
    /// something.
    Danger,
    /// Filled with the control color: an ordinary button.
    #[default]
    Default,
    /// Flat: filled only under the pointer or while pressed in, as in a
    /// toolbar.
    Ghost,
    /// Filled with the accent, for the action a form or dialog proposes.
    Primary,
    /// An option of a segmented control: muted and flat at rest, the
    /// foreground under the pointer, and, as a toggle pressed in, filled
    /// with the selected row's color in the accent, with no outline: the
    /// chosen option sits on the control's track as a tinted pill.
    Segment,
}

/// What became of an input offered to a [`Button`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ButtonResponse {
    /// The user activated the push button: act on it.
    Clicked,
    /// The button used the input; nothing happened yet.
    Handled,
    /// The input is not the button's.
    Ignored,
    /// The user pressed the toggle button in (`true`) or out.
    Toggled(bool),
}

/// What the app's state says a [`Button`] shows, for [`Control::sync`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ButtonProps<'a> {
    /// Whether a toggle button is pressed in, or `None` for a push button.
    pub active: Option<bool>,
    /// Whether it is a compact button, which it is measured as before it is
    /// first drawn.
    pub compact: bool,
    /// Whether it takes input.
    pub enabled: bool,
    /// What it says; empty for an icon-only button.
    pub label: &'a str,
}

/// How one button is painted: what it shows and the state it is in. The
/// widgets that draw buttons of their own (a dialog, a toolbar) paint them
/// through it, so every button looks alike.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ButtonFace<'a> {
    /// Whether it is a toggle pressed in.
    pub(crate) active: bool,
    /// Whether it uses compact inline padding.
    pub(crate) compact: bool,
    /// Whether it takes input; drawn muted when not.
    pub(crate) enabled: bool,
    /// Whether it is lined with the accent, as its owner's focused button.
    pub(crate) focus_ring: bool,
    /// How lit it is by the pointer over it, from 0 (not at all) to 1,
    /// part way while a hover fades in or out.
    pub(crate) hover: f32,
    /// The icon left of the label, if any.
    pub(crate) icon: Option<&'a AnyIcon>,
    /// What it says; may be empty.
    pub(crate) label: &'a str,
    /// Whether the icon is drawn in the theme's text color (muted while
    /// disabled) rather than in the label's, which a ghost tone or a
    /// filled look may color.
    pub(crate) neutral_icon: bool,
    /// Whether it is held down under the pointer.
    pub(crate) pressed: bool,
    /// The letter that chooses it, underlined in the label where the label
    /// has it, as desktop dialogs mark their keys.
    pub(crate) shortcut: Option<char>,
    /// Optional label color for an inactive ghost button.
    pub(crate) tone: Option<ThemeToken>,
    /// How it looks.
    pub(crate) variant: ButtonVariant,
}

// ========================================================================
// Button Implementations
// ========================================================================

impl Button {
    /// An enabled push button saying `label`, in the default look.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            active: None,
            animated: false,
            compact: false,
            enabled: true,
            fade: HoverFade::new(DEFAULT_HOVER_FADE),
            focused: false,
            hovered: false,
            icon: None,
            label: label.into(),
            layout: None,
            neutral_icon: false,
            pressed: false,
            rings_itself: false,
            tone: None,
            tooltip: None,
            variant: ButtonVariant::Default,
        }
    }

    /// An enabled push button showing only `icon`, drawn in the label's
    /// color, as square as it is tall. Give it a tooltip
    /// with [`Button::with_tooltip`]: screen readers name it by that.
    pub fn icon(icon: impl Into<AnyIcon>) -> Self {
        Self {
            icon: Some(icon.into()),
            ..Self::new(String::new())
        }
    }

    /// This button showing `icon` left of its label.
    pub fn with_icon(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            icon: Some(icon.into()),
            ..self
        }
    }

    /// This button in compact inline padding, for headers, breadcrumbs, and
    /// dense toolbars.
    pub fn compact(self) -> Self {
        Self {
            compact: true,
            ..self
        }
    }

    /// This button's label in `tone` when rendered as a ghost button at rest;
    /// [`ThemeToken::Muted`] lifts to the foreground under the pointer.
    pub fn with_tone(self, tone: ThemeToken) -> Self {
        Self {
            tone: Some(tone),
            ..self
        }
    }

    /// This button in the look `variant`.
    pub fn with_variant(self, variant: ButtonVariant) -> Self {
        Self { variant, ..self }
    }

    /// This button taking input (`true`), or disabled: drawn muted and
    /// leaving every input alone.
    pub fn with_enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    /// This button as a toggle that stays pressed in (`active`) or out,
    /// flipping each time it is activated.
    pub fn toggle(self, active: bool) -> Self {
        Self {
            active: Some(active),
            ..self
        }
    }

    /// This button with `tooltip` as the help the app shows while the
    /// pointer rests on it (see [`Button::tooltip_hover`]). Screen readers
    /// read it as the button's description, or as its name when it shows
    /// only an icon.
    pub fn with_tooltip(self, tooltip: impl Into<String>) -> Self {
        Self {
            tooltip: Some(tooltip.into()),
            ..self
        }
    }

    /// Whether a toggle button is pressed in; `false` for a push button.
    pub fn is_active(&self) -> bool {
        self.active.unwrap_or(false)
    }

    /// Presses a toggle button in (`true`) or out, as the app's state says,
    /// without a response. Does nothing to a push button.
    pub fn set_active(&mut self, active: bool) {
        if let Some(current) = &mut self.active {
            *current = active;
        }
    }

    /// Whether it takes input.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Lets it take input (`true`), or disables it.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.hovered &= enabled;
        self.pressed &= enabled;
        if !enabled {
            self.fade.set_hovered(None, clock::now());
        }
    }

    /// How wide it is drawn in `frame` with `theme`'s label font when it
    /// has the room: its icon and label with padding on both sides, or a
    /// square for an icon-only button. Lay buttons out with it before
    /// drawing them.
    pub fn width(&self, frame: &Frame, theme: &Theme) -> f32 {
        self.face().width(frame, theme)
    }

    /// Where the button was drawn and its tooltip text, while the pointer
    /// is over it and it has a tooltip; hand them to
    /// [`Tooltip::hover`](crate::widgets::Tooltip::hover), and call
    /// [`Tooltip::leave`](crate::widgets::Tooltip::leave) when this is `None`.
    pub fn tooltip_hover(&self) -> Option<(Rect, &str)> {
        let rect = self.layout.filter(|_| self.hovered)?;
        Some((rect, self.tooltip.as_deref()?))
    }

    /// Shows `icon` left of its label (none for `None`), drawn in the
    /// theme's text color whatever its state, with `name` as its tooltip,
    /// which names a button without a label to screen readers: as a tree's
    /// button shows them, copied in at each frame.
    pub(crate) fn show_icon(&mut self, icon: Option<&AnyIcon>, name: Option<&str>) {
        if self.icon.as_ref() != icon {
            self.icon = icon.cloned();
        }
        if self.tooltip.as_deref() != name {
            self.tooltip = name.map(str::to_owned);
        }
        self.neutral_icon = true;
    }

    /// This button lining itself with the accent while it has the keyboard,
    /// for a widget that moves the keyboard among its own parts.
    pub(crate) fn with_own_ring(self) -> Self {
        Self {
            rings_itself: true,
            ..self
        }
    }

    /// Sets the tooltip, which names an icon-only button to screen readers,
    /// for a widget whose button's meaning changes.
    pub(crate) fn show_tooltip(&mut self, tooltip: &str) {
        if self.tooltip.as_deref() != Some(tooltip) {
            self.tooltip = Some(tooltip.to_owned());
        }
    }

    /// Sets the label tone of a ghost button, as a tree's button is told each
    /// frame.
    pub(crate) fn show_tone(&mut self, tone: Option<ThemeToken>) {
        self.tone = tone;
    }

    /// Puts it in the look `variant`, as a tree's button is told at each
    /// frame.
    pub(crate) fn show_variant(&mut self, variant: ButtonVariant) {
        self.variant = variant;
    }

    /// Its tooltip, pointed at or not.
    pub(crate) fn tooltip(&self) -> Option<&str> {
        self.tooltip.as_deref()
    }

    /// Where the button was drawn last, or `None` before the first frame.
    pub(crate) fn drawn(&self) -> Option<Rect> {
        self.layout
    }

    /// Describes the button as last drawn to screen readers as `id`: a
    /// button named by its label (or its tooltip when it shows only an
    /// icon), described by its tooltip, saying whether a toggle is pressed
    /// in, clickable while enabled. Nothing before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(rect) = self.layout else {
            return;
        };
        let mut node = Node::new(AccessRole::Button);
        match (self.label.is_empty(), &self.tooltip) {
            (true, Some(tooltip)) => node.set_label(tooltip.as_str()),
            (false, Some(tooltip)) => {
                node.set_label(self.label.as_str());
                node.set_description(tooltip.as_str());
            }
            (_, None) => node.set_label(self.label.as_str()),
        }
        if let Some(active) = self.active {
            node.set_toggled(active.into());
        }
        match self.enabled {
            true => node.add_action(Action::Click),
            false => node.set_disabled(),
        }
        frame.access(id, rect, node);
    }

    /// Does what a screen reader's `action` on the button described as
    /// `id` asks: a click activates it. Ignored for other actions and
    /// nodes, and while disabled.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> ButtonResponse {
        match action {
            AccessAction::Click(target) if target == id => self.activate(),
            AccessAction::Click(_)
            | AccessAction::Decrement(_)
            | AccessAction::Focus(_)
            | AccessAction::Increment(_)
            | AccessAction::SelectText(_)
            | AccessAction::SetText(_) => ButtonResponse::Ignored,
        }
    }

    /// Activates it, when enabled: flips a toggle, clicks a push button.
    fn activate(&mut self) -> ButtonResponse {
        if !self.enabled {
            return ButtonResponse::Ignored;
        }
        match &mut self.active {
            Some(active) => {
                *active = !*active;
                ButtonResponse::Toggled(*active)
            }
            None => ButtonResponse::Clicked,
        }
    }

    /// Reacts to `key`, as the module documentation lists, while focused.
    fn handle_key(&mut self, key: Key) -> ButtonResponse {
        if !self.focused {
            return ButtonResponse::Ignored;
        }
        match key.code {
            KeyCode::Char(' ') | KeyCode::Enter if key.mods == Mods::NONE => self.activate(),
            KeyCode::Backspace
            | KeyCode::Char(_)
            | KeyCode::Delete
            | KeyCode::Down
            | KeyCode::End
            | KeyCode::Enter
            | KeyCode::Esc
            | KeyCode::F(_)
            | KeyCode::Home
            | KeyCode::Insert
            | KeyCode::Left
            | KeyCode::PageDown
            | KeyCode::PageUp
            | KeyCode::Right
            | KeyCode::Tab
            | KeyCode::Up => ButtonResponse::Ignored,
        }
    }

    /// Reacts to a left press or release at `point`: a press over it holds
    /// it down, and the release activates it when over it.
    fn press(&mut self, pressed: bool, point: Point) -> ButtonResponse {
        let over = self.is_over(point);
        match (pressed, self.pressed) {
            (true, _) if over => {
                self.pressed = true;
                ButtonResponse::Handled
            }
            (false, true) => {
                self.pressed = false;
                match over {
                    true => self.activate(),
                    false => ButtonResponse::Handled,
                }
            }
            (true, _) | (false, false) => ButtonResponse::Ignored,
        }
    }

    /// Whether `point` is over the button as last drawn.
    fn is_over(&self, point: Point) -> bool {
        self.layout.is_some_and(|rect| rect.contains(point))
    }

    /// Follows the pointer to `point` (`None` outside the window), asking a
    /// redraw when it entered or left; says whether it is over.
    fn follow_pointer(&mut self, point: Option<Point>, cx: &mut EventCx<'_>) -> bool {
        let over = self.enabled && point.is_some_and(|point| self.is_over(point));
        if over != self.hovered {
            self.hovered = over;
            self.fade.set_reduced_motion(cx.reduced_motion());
            self.fade.set_hovered(over.then_some(()), clock::now());
            cx.request_redraw();
        }
        over
    }

    /// How the button is painted now.
    fn face(&self) -> ButtonFace<'_> {
        ButtonFace {
            active: self.is_active(),
            compact: self.compact,
            enabled: self.enabled,
            focus_ring: self.focused && self.rings_itself,
            hover: match self.animated {
                true => self.fade.level(&(), clock::now()),
                false => hover_light(self.hovered),
            },
            icon: self.icon.as_ref(),
            label: &self.label,
            neutral_icon: self.neutral_icon,
            pressed: self.pressed && self.hovered,
            shortcut: None,
            tone: self.tone,
            variant: self.variant,
        }
    }
}

impl Widget for Button {
    type Output = Rect;
    type Response = ButtonResponse;

    /// Reacts to `input`: keys as the module documentation lists while
    /// focused, a left press and release over it activating it, and the
    /// pointer lighting it. Asks for a redraw whenever it used the input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> ButtonResponse {
        let response = match input {
            Input::Key(key) if self.enabled => self.handle_key(*key),
            Input::PointerButton(button)
                if button.button == PointerButton::Left && self.enabled =>
            {
                self.follow_pointer(Some(button.position), cx);
                self.press(button.pressed, button.position)
            }
            Input::PointerMoved(position) => match self.follow_pointer(Some(*position), cx) {
                true => ButtonResponse::Handled,
                false => ButtonResponse::Ignored,
            },
            Input::PointerLeft => {
                self.follow_pointer(None, cx);
                ButtonResponse::Ignored
            }
            Input::FocusLost if self.pressed => {
                self.pressed = false;
                ButtonResponse::Handled
            }
            Input::KeyReleased(_)
            | Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::TextDropped(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::Key(_)
            | Input::PointerButton(_)
            | Input::Wheel(_) => ButtonResponse::Ignored,
        };
        // A move that changed what is lit asked for its own.
        let moved = matches!(input, Input::PointerMoved(_));
        if !response.is_ignored() && !moved {
            cx.request_redraw();
        }
        response
    }

    /// Draws the button at the left of `area`, centered down it, as wide as
    /// [`Button::width`] says (cut to `area`), and returns where it was
    /// drawn.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        let width = self.width(frame, theme).min(area.width);
        let height = MeasureCx::new(frame, theme)
            .control_height(size_of(self.compact))
            .min(area.height);
        let y = (area.y + (area.height - height) / 2.0).round();
        let rect = Rect::new(area.x, y, width, height);
        self.fade.set_duration(theme.motion.hover_fade);
        self.fade.set_reduced_motion(frame.reduced_motion());
        self.face().draw(frame, rect, theme);
        self.layout = Some(rect);
        rect
    }

    /// Tells it whether it has the keyboard: it takes keys only while it
    /// does (a [`FocusTree`](crate::FocusTree) draws the focus ring around
    /// it).
    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    /// Whether the app last said it has the keyboard.
    fn is_focused(&self) -> bool {
        self.focused
    }

    /// Asks for the next frame of a hover fade under way, returning when
    /// it is due; `None` at rest. A button whose app never calls it shows
    /// its hover at once, as it does while motion is reduced.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        self.animated = true;
        self.fade.set_reduced_motion(cx.reduced_motion());
        let next = self.fade.next_frame(clock::now())?;
        cx.request_redraw_at(next);
        Some(next)
    }
}

impl Control for Button {
    type Props<'a> = ButtonProps<'a>;
    type Value = ();

    /// Makes it a push button or a toggle pressed in or out, enables or
    /// disables it, and relabels it as `props` say.
    fn sync(&mut self, props: ButtonProps<'_>) {
        self.active = props.active;
        self.compact = props.compact;
        self.set_enabled(props.enabled);
        if self.label != props.label {
            props.label.clone_into(&mut self.label);
        }
    }

    /// A row and a little padding, whatever the width.
    fn measure(&self, _width: f32, cx: &MeasureCx) -> f32 {
        cx.control_height(size_of(self.compact))
    }

    /// An activation: a push button clicked or a toggle flipped. A toggle's
    /// new state is the opposite of the `active` its props gave it.
    fn changed(&self, response: ButtonResponse) -> Option<()> {
        match response {
            ButtonResponse::Clicked | ButtonResponse::Toggled(_) => Some(()),
            ButtonResponse::Handled | ButtonResponse::Ignored => None,
        }
    }
}

impl Response for ButtonResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// ButtonFace Implementations
// ========================================================================

impl ButtonFace<'_> {
    /// How wide the button is drawn: its content with the theme's room for
    /// its size on both sides, or a square as tall as it is without a label.
    pub(crate) fn width(&self, frame: &Frame, theme: &Theme) -> f32 {
        let cx = MeasureCx::new(frame, theme);
        let size = size_of(self.compact);
        if self.label.is_empty() {
            return cx.control_height(size);
        }
        let padding = cx.px(cx.spacing.control(size).across);
        (self.content_width(frame, theme) + 2.0 * padding).ceil()
    }

    /// Paints the button over `rect`: its look for its role and state (the
    /// fill, the pointer's or a press's layer), the focus ring, and the
    /// icon and label centered in it.
    pub(crate) fn draw(&self, frame: &mut Frame, rect: Rect, theme: &Theme) {
        let scale_factor = frame.scale_factor();
        let look = self.look(theme, scale_factor);
        let ink = look.ink;
        frame.draw_look(rect, &look);
        if self.is_outlined() {
            let style = BoxStyle {
                border: Some(Border {
                    color: Rgba::from(theme.accent),
                    width: logical(ACTIVE_STROKE, scale_factor).max(1.0),
                }),
                fill: theme.accent.with_alpha(0),
                ..theme.shape.highlight(theme.accent, scale_factor)
            };
            frame.draw_box(rect, &style);
        }
        if self.focus_ring {
            let ring = theme.accent;
            let style = BoxStyle {
                border: Some(Border {
                    color: Rgba::from(ring),
                    width: logical(FOCUS_STROKE, scale_factor),
                }),
                fill: ring.with_alpha(0),
                ..theme.shape.highlight(ring, scale_factor)
            };
            frame.draw_box(rect, &style);
        }
        let line = MeasureCx::new(frame, theme).label_line;
        let content = self.content_width(frame, theme);
        let mut x = (rect.x + (rect.width - content).max(0.0) / 2.0).round();
        let y = (rect.y + (rect.height - line) / 2.0).round();
        frame.clipped(rect, |frame| {
            if let Some(icon) = self.icon {
                let side = line.round();
                let ink = match self.neutral_icon && self.enabled {
                    true => theme.foreground,
                    false => ink,
                };
                frame.draw_icon(icon, Rect::new(x, y, side, side), theme, ink);
                x += side + self.icon_gap(label_space(frame, theme));
            }
            if !self.label.is_empty() {
                draw_label(frame, theme, self.label, Point::new(x, y), ink);
                self.underline_shortcut(frame, theme, Point::new(x, y), ink);
            }
        });
    }

    /// Underlines the first letter of the label that is its shortcut,
    /// matched without regard to case, with the label drawn at `at`.
    fn underline_shortcut(&self, frame: &mut Frame, theme: &Theme, at: Point, ink: Rgb) {
        let Some(shortcut) = self.shortcut else {
            return;
        };
        let wanted = shortcut.to_lowercase().next().unwrap_or(shortcut);
        let Some((start, letter)) = self
            .label
            .char_indices()
            .find(|(_, ch)| ch.to_lowercase().next() == Some(wanted))
        else {
            return;
        };
        let scale_factor = frame.scale_factor();
        let line = MeasureCx::new(frame, theme).label_line;
        let left = label_width(frame, theme, &self.label[..start]);
        let width = label_width(frame, theme, &self.label[start..start + letter.len_utf8()]);
        let stroke = logical(SHORTCUT_STROKE, scale_factor).max(1.0);
        let rect = Rect::new(
            (at.x + left).round(),
            (at.y + line - stroke).round(),
            width.round().max(1.0),
            stroke,
        );
        let style = BoxStyle {
            border: None,
            corner_radius: 0.0,
            fill: Rgba::from(ink),
            shadow: None,
        };
        frame.draw_box(rect, &style);
    }

    /// The width of the icon and label side by side, without padding.
    fn content_width(&self, frame: &Frame, theme: &Theme) -> f32 {
        let line = MeasureCx::new(frame, theme).label_line;
        let label = match self.label.is_empty() {
            true => 0.0,
            false => label_width(frame, theme, self.label),
        };
        let icon = match self.icon {
            Some(_) => line.round() + self.icon_gap(label_space(frame, theme)),
            None => 0.0,
        };
        icon + label
    }

    /// The space between the icon and the label, in [`label_space`] units
    /// of `space` pixels: none without a label.
    ///
    /// [`label_space`]: super::label::label_space
    fn icon_gap(&self, space: f32) -> f32 {
        match self.label.is_empty() {
            true => 0.0,
            false => (ICON_GAP_SPACES * space).round(),
        }
    }

    /// The button's look in `theme`: a ghost button is a quiet control,
    /// lit only under the pointer, every other look a filled control, a
    /// primary or danger one in the accent or the danger color with its
    /// ink; a toggle pressed in is selected.
    pub(crate) fn look(&self, theme: &Theme, scale_factor: f64) -> Look {
        let role = match self.variant {
            ButtonVariant::Ghost | ButtonVariant::Segment => Role::Quiet,
            ButtonVariant::Danger | ButtonVariant::Default | ButtonVariant::Primary => {
                Role::Control
            }
        };
        let state = Interaction {
            disabled: !self.enabled,
            holds_hover: false,
            hover: self.hover,
            pressed: self.pressed,
            selected: self.active,
        };
        let mut look = theme.look(role, state, scale_factor);
        let lit = self.hover > 0.0 || self.pressed;
        match (self.enabled, self.variant) {
            (true, ButtonVariant::Primary) => {
                look.fill = Some(theme.accent);
                look.ink = theme.background;
            }
            (true, ButtonVariant::Danger) => {
                look.fill = Some(theme.danger);
                look.ink = theme.on_danger;
            }
            (true, ButtonVariant::Ghost) => {
                look.ink = match self.tone {
                    Some(ThemeToken::Muted) if lit => theme.foreground,
                    Some(token) => theme.color(token),
                    None => theme.foreground,
                };
            }
            (true, ButtonVariant::Segment) if self.active => {
                look.fill = Some(theme.selected_row);
                look.ink = theme.accent;
            }
            (true, ButtonVariant::Segment) => {
                look.ink = match lit {
                    true => theme.foreground,
                    false => theme.muted,
                };
            }
            _ => {}
        }
        look
    }

    /// Whether it is outlined in the accent: a toggle pressed in, enabled,
    /// whose fill is the quiet hover fill rather than a color of its own.
    fn is_outlined(&self) -> bool {
        self.active
            && self.enabled
            && matches!(self.variant, ButtonVariant::Default | ButtonVariant::Ghost)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The light of a button `hovered` or not, drawn at once without a fade.
pub(crate) fn hover_light(hovered: bool) -> f32 {
    match hovered {
        true => 1.0,
        false => 0.0,
    }
}

/// How wide a button showing `label` and `icon` is drawn in `frame` with
/// `theme` when it has the room, as [`Button::width`] measures one: its
/// face's width, whatever its state or look.
pub(crate) fn natural_width(
    frame: &Frame,
    theme: &Theme,
    label: &str,
    icon: Option<&AnyIcon>,
    compact: bool,
) -> f32 {
    let face = ButtonFace {
        active: false,
        compact,
        enabled: true,
        focus_ring: false,
        hover: 0.0,
        icon,
        label,
        neutral_icon: true,
        pressed: false,
        shortcut: None,
        tone: None,
        variant: ButtonVariant::Default,
    };
    face.width(frame, theme)
}

/// The size of a button `compact` or not.
pub(crate) fn size_of(compact: bool) -> ControlSize {
    match compact {
        true => ControlSize::Compact,
        false => ControlSize::Regular,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;
    use crate::base::key::parse_key;
    use crate::base::theme::LabelFont;
    use crate::input::event::ButtonInput;
    use crate::render::font::FaceWeights;
    use crate::render::image::Svg;
    use crate::testing::{TestWindow, ui_text};
    use crate::widgets::toolbar::{ToolButton, Toolbar, ToolbarItem};

    /// A one-color square, as an icon.
    const SQUARE: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8"/></svg>"#;

    fn key(spec: &str) -> Input {
        Input::Key(parse_key(spec).expect("a valid key"))
    }

    fn left(pressed: bool, point: Point) -> Input {
        let input = match pressed {
            true => ButtonInput::press(PointerButton::Left, point),
            false => ButtonInput::release(PointerButton::Left, point),
        };
        Input::PointerButton(input)
    }

    /// `button` drawn at the top left of `window`, returning where.
    fn draw(window: &TestWindow, button: &mut Button) -> Rect {
        let mut frame = window.frame();
        let bounds = frame.bounds();
        button.draw(&mut frame, bounds, &Theme::dark())
    }

    fn center(rect: Rect) -> Point {
        Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    }

    #[test]
    fn test_space_and_enter_activate_only_while_focused_and_a_toggle_flips() {
        let mut window = TestWindow::new(300, 60);
        let mut button = Button::new("Save");
        assert_eq!(
            window.feed(&mut button, &key("<space>")),
            ButtonResponse::Ignored
        );
        button.set_focused(true);
        assert_eq!(
            window.feed(&mut button, &key("<cr>")),
            ButtonResponse::Clicked
        );
        assert!(window.take_redraw());
        assert_eq!(
            window.feed(&mut button, &key("C-<cr>")),
            ButtonResponse::Ignored
        );
        let mut case = Button::new("Aa").toggle(false);
        case.set_focused(true);
        assert_eq!(
            window.feed(&mut case, &key("<space>")),
            ButtonResponse::Toggled(true)
        );
        assert_eq!(
            window.feed(&mut case, &key("<space>")),
            ButtonResponse::Toggled(false)
        );
        assert!(!case.is_active());
    }

    #[test]
    fn test_a_click_activates_on_release_inside_and_not_when_released_outside() {
        let mut window = TestWindow::new(300, 60);
        let mut button = Button::new("Save");
        let rect = draw(&window, &mut button);
        let inside = center(rect);
        let outside = Point::new(rect.x + rect.width + 20.0, inside.y);
        assert_eq!(
            window.feed(&mut button, &left(true, outside)),
            ButtonResponse::Ignored
        );
        assert_eq!(
            window.feed(&mut button, &left(true, inside)),
            ButtonResponse::Handled
        );
        assert_eq!(
            window.feed(&mut button, &left(false, inside)),
            ButtonResponse::Clicked
        );
        window.feed(&mut button, &left(true, inside));
        window.feed(&mut button, &Input::PointerMoved(outside));
        assert_eq!(
            window.feed(&mut button, &left(false, outside)),
            ButtonResponse::Handled,
            "taken back by moving away"
        );
        assert_eq!(
            window.feed(&mut button, &left(false, inside)),
            ButtonResponse::Ignored,
            "a release without a press"
        );
    }

    #[test]
    fn test_a_disabled_button_leaves_keys_clicks_and_readers_alone() {
        let mut window = TestWindow::new(300, 60);
        let mut button = Button::new("Save").with_enabled(false);
        button.set_focused(true);
        let inside = center(draw(&window, &mut button));
        window.feed(&mut button, &left(true, inside));
        assert_eq!(
            window.feed(&mut button, &left(false, inside)),
            ButtonResponse::Ignored
        );
        assert_eq!(
            window.feed(&mut button, &key("<space>")),
            ButtonResponse::Ignored
        );
        let id = FocusId::new("save");
        assert_eq!(
            button.access_action(id, AccessAction::Click(id)),
            ButtonResponse::Ignored
        );
    }

    #[test]
    fn test_buttons_describe_their_names_toggle_state_and_availability() {
        let window = TestWindow::new(400, 60);
        let mut frame = window.frame();
        let bounds = frame.bounds();
        let svg = Svg::parse(SQUARE).expect("a valid svg");
        let mut grid = Button::icon(svg).with_tooltip("Grid view").toggle(true);
        let mut delete = Button::new("Delete")
            .with_variant(ButtonVariant::Danger)
            .with_enabled(false);
        grid.draw(&mut frame, bounds, &Theme::dark());
        delete.draw(&mut frame, bounds, &Theme::dark());
        let (grid_id, delete_id) = (FocusId::new("grid"), FocusId::new("delete"));
        grid.access(&mut frame, grid_id);
        delete.access(&mut frame, delete_id);
        assert_eq!(
            ui_text(&frame, "t"),
            "Window \"t\" focused\n\
             \x20 Button \"Grid view\" checked\n\
             \x20 Button \"Delete\" disabled\n"
        );
        assert_eq!(
            grid.access_action(grid_id, AccessAction::Click(grid_id)),
            ButtonResponse::Toggled(false)
        );
    }

    #[test]
    fn test_the_tooltip_is_offered_only_while_the_pointer_is_over() {
        let mut window = TestWindow::new(300, 60);
        let mut button = Button::new("Save").with_tooltip("Save the file");
        let rect = draw(&window, &mut button);
        assert_eq!(button.tooltip_hover(), None);
        window.feed(&mut button, &Input::PointerMoved(center(rect)));
        assert_eq!(button.tooltip_hover(), Some((rect, "Save the file")));
        window.feed(&mut button, &Input::PointerLeft);
        assert_eq!(button.tooltip_hover(), None);
    }

    #[test]
    fn test_faces_keep_their_widths_and_height_and_a_toolbar_its_natural_width() {
        // The faces a toolbar lays out by: a label the theme's room in from
        // each side, an icon a label line square half a cell from its
        // label, and a label line tall with the theme's room above and
        // below.
        let window = TestWindow::new(400, 60);
        let frame = window.frame();
        let theme = Theme::dark();
        let metrics = frame.cell_metrics();
        let cx = MeasureCx::new(&frame, &theme);
        let room = theme.spacing.regular;
        let svg = Svg::parse(SQUARE).expect("a valid svg");
        let width = |button: Button| button.width(&frame, &theme);
        let label = |text: &str| label_width(&frame, &theme, text);
        let padded = |content: f32| (content + 2.0 * cx.px(room.across)).ceil();
        let icon = cx.label_line.round() + (ICON_GAP_SPACES * cx.label_space).round();
        let height = cx.label_line.round() + 2.0 * cx.px(room.down);
        assert_eq!(cx.control_height(ControlSize::Regular), height);
        assert_eq!(width(Button::new("Save")), padded(label("Save")));
        assert_eq!(width(Button::icon(svg.clone())), height, "a square");
        assert_eq!(
            width(Button::new("Save").with_icon(svg.clone())),
            padded(icon + label("Save"))
        );
        let toolbar = Toolbar::new(vec![
            ToolButton::new(0).with_label("Open").into(),
            ToolButton::new(1)
                .with_icon(svg.clone())
                .with_tooltip("Back")
                .into(),
            ToolbarItem::Separator,
            ToolbarItem::Group(vec![
                ToolButton::new(2)
                    .with_label("Grid")
                    .with_icon(svg)
                    .toggle(true),
                ToolButton::new(3).with_label("List"),
            ]),
        ]);
        // Four items, a cell wide separator, and three gaps of 2 pixels.
        let faces =
            padded(label("Open")) + height + padded(icon + label("Grid")) + padded(label("List"));
        assert_eq!(
            toolbar.natural_width(&frame, &theme),
            faces + metrics.width.round() + 3.0 * 2.0
        );
    }

    #[test]
    fn test_a_button_is_its_label_line_and_the_theme_s_room_whatever_the_font() {
        // Sized by the font its label is drawn in, never the grid's when they
        // differ, and padded in pixels that stay put as the font grows.
        let mut frame = offscreen::plain_frame(400, 200);
        let cell = frame.cell_metrics().height;
        let mut theme = Theme::dark();
        let mut faces = Vec::new();
        for ui_size in [9.0, 13.0, 20.0] {
            frame.set_ui_font(ui_size, FaceWeights::DEFAULT, None);
            for label_font in [LabelFont::Proportional, LabelFont::Cells] {
                theme.label_font = label_font;
                let cx = MeasureCx::new(&frame, &theme);
                let line = match label_font {
                    LabelFont::Proportional => frame.ui_line_height(),
                    LabelFont::Cells => cell,
                };
                assert_eq!(cx.label_line, line, "{label_font:?} at {ui_size}");
                for size in [ControlSize::Regular, ControlSize::Compact] {
                    let room = theme.spacing.control(size);
                    let mut button = Button::new("Save");
                    button.compact = size == ControlSize::Compact;
                    let height = button.measure(f32::INFINITY, &cx);
                    assert_eq!(height, line.round() + 2.0 * f32::from(room.down));
                    let inset = cx.bar_height(size) - height;
                    assert_eq!(inset, 2.0 * f32::from(room.bar_inset));
                    assert!(inset > 0.0, "a bar's controls never touch its edges");
                }
                if label_font == LabelFont::Proportional {
                    faces.push(cx.control_height(ControlSize::Regular));
                }
            }
        }
        assert!(faces[0] < faces[1] && faces[1] < faces[2], "{faces:?}");
        let cx = MeasureCx {
            scale_factor: 2.0,
            ..MeasureCx::new(&frame, &theme)
        };
        let room = theme.spacing.regular;
        assert_eq!(
            cx.control_height(ControlSize::Regular),
            cx.label_line.round() + 4.0 * f32::from(room.down),
            "its room in logical pixels, doubled at twice the scale"
        );
    }

    #[test]
    fn test_a_tree_s_icon_keeps_the_text_color_where_the_label_takes_the_accent() {
        let theme = Theme::dark();
        let svg = Svg::parse(SQUARE).expect("a valid svg");
        let accent = |button: Button| {
            button
                .with_variant(ButtonVariant::Ghost)
                .with_tone(ThemeToken::Accent)
        };
        let mut own = accent(Button::icon(svg.clone()));
        let mut tree = accent(Button::new(""));
        tree.show_icon(Some(&AnyIcon::from(&svg)), Some("Grid"));
        let row = |index: f32| Rect::new(10.0, 10.0 + 40.0 * index, 300.0, 40.0);
        let Some(snapshot) = offscreen::render(400, 100, |frame| {
            frame.clear(Rgba::from(theme.background));
            own.draw(frame, row(0.0), &theme);
            tree.draw(frame, row(1.0), &theme);
        }) else {
            return;
        };
        let middle = |button: &Button| center(button.layout.expect("drawn"));
        let at = middle(&own);
        snapshot.assert_pixel(at.x, at.y, theme.accent, "its own: the accent");
        let at = middle(&tree);
        snapshot.assert_pixel(at.x, at.y, theme.foreground, "a tree's: the text color");
        assert_eq!(tree.tooltip.as_deref(), Some("Grid"), "named by it");
    }

    #[test]
    fn test_looks_fill_by_variant_and_a_ghost_only_under_the_pointer() {
        let theme = Theme::dark();
        let mut window = TestWindow::new(400, 200);
        let mut primary = Button::new("Go").with_variant(ButtonVariant::Primary);
        let mut ghost = Button::new("Find").with_variant(ButtonVariant::Ghost);
        let mut lit = Button::new("Find").with_variant(ButtonVariant::Ghost);
        let mut active = Button::new("Aa").toggle(true);
        let row = |index: f32| Rect::new(10.0, 10.0 + 40.0 * index, 300.0, 40.0);
        let rect = draw(&window, &mut lit);
        window.feed(&mut lit, &Input::PointerMoved(center(rect)));
        let Some(snapshot) = offscreen::render(400, 200, |frame| {
            frame.clear(Rgba::from(theme.background));
            primary.draw(frame, row(0.0), &theme);
            ghost.draw(frame, row(1.0), &theme);
            lit.draw(frame, row(2.0), &theme);
            active.draw(frame, row(3.0), &theme);
        }) else {
            return;
        };
        let corner = |button: &Button| {
            let rect = button.layout.expect("drawn");
            (rect.x + 2.0, rect.y + 2.0)
        };
        let (x, y) = corner(&primary);
        snapshot.assert_pixel(x, y, theme.accent, "primary: the accent");
        let (x, y) = corner(&ghost);
        snapshot.assert_pixel(x, y, theme.background, "a ghost at rest");
        let rect = active.layout.expect("drawn");
        let (x, y) = (rect.x + 4.0, rect.y + rect.height / 2.0);
        let kept = active.face().look(&theme, 1.0).over(theme.background);
        snapshot.assert_pixel(x, y, kept, "a toggle pressed in: lit over its fill");
        let (x, y) = (rect.x + rect.width / 2.0, rect.y);
        snapshot.assert_pixel(x, y, theme.accent, "a toggle pressed in: an accent outline");
        let (x, y) = corner(&lit);
        assert_ne!(
            snapshot.pixel(x, y),
            theme.background,
            "a ghost under the pointer is filled"
        );
    }

    #[test]
    fn test_a_plain_button_rests_on_the_control_fill_and_a_toggle_pressed_in_stays_lit() {
        let theme = Theme::dark();
        let look = |button: &Button| button.face().look(&theme, 1.0);
        let plain = look(&Button::new("Save"));
        assert_eq!(
            (plain.fill, plain.ink),
            (Some(theme.control), theme.foreground)
        );
        assert_eq!(plain.layer, None, "unlit at rest");
        let mut disabled = Button::new("Print").with_variant(ButtonVariant::Primary);
        disabled.set_enabled(false);
        let disabled = look(&disabled);
        assert_eq!(
            (disabled.fill, disabled.ink),
            (Some(theme.control), theme.muted)
        );
        let pressed_in = look(&Button::new("Aa").toggle(true));
        assert_eq!(pressed_in.fill, Some(theme.control));
        assert!(pressed_in.layer.is_some(), "lit while pressed in");
    }

    #[test]
    fn test_compact_button_is_narrower_and_shorter_than_default() {
        let window = TestWindow::new(300, 60);
        let mut regular = Button::new("System").with_variant(ButtonVariant::Ghost);
        let mut compact = Button::new("System")
            .with_variant(ButtonVariant::Ghost)
            .compact();
        let regular_rect = draw(&window, &mut regular);
        let compact_rect = draw(&window, &mut compact);
        assert!(compact_rect.width < regular_rect.width);
        assert!(compact_rect.height < regular_rect.height);
    }

    #[test]
    fn test_muted_ghost_lifts_to_foreground_on_hover_and_active_ghost_toggle_tints() {
        let theme = Theme::dark();
        let look = |button: &Button| button.face().look(&theme, 1.0);
        let at_rest = Button::new("System")
            .with_variant(ButtonVariant::Ghost)
            .with_tone(ThemeToken::Muted);
        let rest = look(&at_rest);
        assert_eq!((rest.fill, rest.layer, rest.ink), (None, None, theme.muted));

        let mut hovered = at_rest.clone();
        hovered.hovered = true;
        let lit = look(&hovered);
        assert!(lit.layer.is_some(), "lit under the pointer");
        assert_eq!(lit.ink, theme.foreground, "its ink lifted");

        let mut active = Button::new("Flat")
            .with_variant(ButtonVariant::Ghost)
            .toggle(true);
        let kept = look(&active).layer.expect("lit while pressed in");
        active.hovered = true;
        let more = look(&active).layer.expect("lit");
        assert!(more.a > kept.a, "the pointer adds to it");
    }

    #[test]
    fn test_a_segment_is_muted_at_rest_and_chosen_a_tinted_pill_in_the_accent_unoutlined() {
        let theme = Theme::dark();
        let look = |button: &Button| button.face().look(&theme, 1.0);
        let option = Button::new("US").with_variant(ButtonVariant::Segment);
        let rest = look(&option);
        assert_eq!((rest.fill, rest.ink), (None, theme.muted), "flat and muted");
        let mut hovered = option.clone();
        hovered.hovered = true;
        assert_eq!(
            look(&hovered).ink,
            theme.foreground,
            "lifted under the pointer"
        );
        let chosen = option.toggle(true);
        let pill = look(&chosen);
        assert_eq!(
            (pill.fill, pill.ink),
            (Some(theme.selected_row), theme.accent)
        );
        assert!(!chosen.face().is_outlined(), "no accent outline");
    }
}
