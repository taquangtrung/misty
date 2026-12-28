//! [`ActionMenu`]: a card of actions to choose from, with the switches
//! that change what they do: a title, the switches
//! (each a key, a check box or radio dot, a label, and the flag it passes),
//! and the commands, each a key and a label.
//!
//! The card answers the same keys whatever it holds: Down or `C-n` and Up
//! or `C-p` move the selection, stopping at the ends; Enter or Space
//! chooses the selected row; Esc or `C-g` closes the card. Any other key
//! typed is the start of a row's own key: a row whose key is typed whole
//! is chosen at once (`-a` takes two keys, `c` one), a key no row's starts
//! with is not the card's. A click on a row chooses it.
//!
//! The card is centred in the area it is drawn in, and keeps the size it
//! grew to while it is open, so flipping a switch never jumps it. Its title
//! line moves it: drag it and it stays where it is put. A click outside the
//! card closes it. An app with keys of its own drives the selection with
//! [`ActionMenu::set_selected`] and offers the card only the pointer.
//!
//! Choosing a switch does not flip it: the app decides what a switch
//! changes (radio switches turn the others in their group off), then says
//! so with [`ActionMenu::set_checked`]. Choosing a command is the app's to
//! run, with the switches that are on.

use super::super::app::context::EventCx;
use super::super::app::control::MeasureCx;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::look::{Interaction, Role};
use super::super::base::styled::{Span, StyledText, TextColor};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::super::render::icon::logical;
use super::checkbox::{LABEL_GAP_SPACES, MARK_SHARE, draw_check_box};
use super::label::{draw_styled_label, fit_label, label_space, label_width, styled_label_width};
use super::popup::Popup;
use super::popup_frame::{
    FrameHeader, FrameParts, draw_frame_header, frame_header_height, frame_title,
};
use super::radio::draw_radio_dot;

// ========================================================================
// Constants
// ========================================================================

/// The space inside the card's left and right edges, in [`label_space`]
/// units.
const EDGE_SPACES: f32 = 1.0;

/// The space between a row's key and what follows it, in [`label_space`]
/// units.
const KEY_GAP_SPACES: f32 = 2.0;

/// The widest a label is shown, in [`label_space`] units; a longer one
/// ends in an ellipsis.
const MAX_LABEL_SPACES: f32 = 60.0;

/// The space above and below the card's lines, in logical pixels.
const PADDING_Y: f32 = 4.0;

// ========================================================================
// Data Structures
// ========================================================================

/// An action menu card: its switches, its commands, and the row selected.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionMenu {
    /// The commands, in order, under the switches.
    commands: Vec<ActionMenuCommand>,
    /// Where each row was drawn last, for the pointer.
    drawn: Vec<(Rect, ActionMenuRow)>,
    /// Where the title line was drawn last, which moves the card.
    drawn_title: Option<Rect>,
    /// The share of its area the card takes across and down, when it is
    /// one size whatever it lists.
    area_share: Option<(f32, f32)>,
    /// Where the whole card was drawn last.
    drawn_card: Option<Rect>,
    /// Where a drag of the title began and the offset then, while it runs.
    grab: Option<(Point, Point)>,
    /// How far the user moved the card from the centre of its area.
    offset: Point,
    /// The keys typed so far toward a row's key.
    pending: String,
    /// The index of the row selected, counting the switches first.
    selected: usize,
    /// The size the card grew to while open, which it never shrinks below.
    size_floor: (f32, f32),
    /// The switches, in order.
    switches: Vec<ActionMenuSwitch>,
    /// What the card is for, at its top; empty for no title.
    title: String,
}

/// A command of an [`ActionMenu`].
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ActionMenuCommand {
    /// The keys that choose it, as they are typed: `c`, `P`.
    pub key: String,
    /// What it does.
    pub label: String,
}

/// A switch of an [`ActionMenu`], which changes what its commands do.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ActionMenuSwitch {
    /// Whether it is on.
    pub checked: bool,
    /// What it passes to the commands when it is on, shown after its label:
    /// `--all`. `None` shows none.
    pub flag: Option<String>,
    /// The keys that choose it, as they are typed: `-a`.
    pub key: String,
    /// How it is drawn: a check box, or a radio dot for one of several of
    /// which one is on.
    pub kind: SwitchKind,
    /// What it changes.
    pub label: String,
}

/// How an [`ActionMenuSwitch`] is drawn.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum SwitchKind {
    /// A check box: a switch on its own.
    #[default]
    Checkbox,
    /// A radio dot: one of several switches of which at most one is on.
    Radio,
}

/// A row of an [`ActionMenu`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ActionMenuRow {
    /// The command at this index.
    Command(usize),
    /// The switch at this index.
    Switch(usize),
}

/// What became of an input offered to an [`ActionMenu`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ActionMenuResponse {
    /// This row was chosen: by its key, by Enter or Space, or by a click.
    Activated(ActionMenuRow),
    /// Esc or `C-g` closed the card; the app drops it.
    Closed,
    /// The input was the card's.
    Handled,
    /// The input was not the card's.
    Ignored,
}

/// What a key does in any action menu, whatever its rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CardKey {
    /// Choose the row selected.
    Choose,
    /// Close the card.
    Close,
    /// Select the next row.
    Next,
    /// Select the row before.
    Previous,
}

/// A line of a drawn card, top to bottom.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Line<'a> {
    /// A heading over a group of rows.
    Heading(&'a str),
    /// A row.
    Row(ActionMenuRow),
    /// A blank line between the groups.
    Space,
    /// The card's title.
    Title,
}

// ========================================================================
// ActionMenu Implementations
// ========================================================================

impl ActionMenu {
    /// A card titled `title` (empty for none) with `switches` over
    /// `commands`, its first row selected.
    pub fn new(
        title: impl Into<String>,
        switches: Vec<ActionMenuSwitch>,
        commands: Vec<ActionMenuCommand>,
    ) -> Self {
        Self {
            commands,
            switches,
            title: title.into(),
            ..Self::default()
        }
    }

    /// This card taking `width` and `height` (0.1 to 1) of the area it is
    /// drawn in, whatever it lists, as a picker given the same shares
    /// does; it grows past them only for rows that would not fit. Without
    /// one, it is as large as its rows.
    pub fn with_area_share(self, width: f32, height: f32) -> Self {
        Self {
            area_share: Some((width.clamp(0.1, 1.0), height.clamp(0.1, 1.0))),
            ..self
        }
    }

    /// Turns the switch at `index` on or off.
    pub fn set_checked(&mut self, index: usize, checked: bool) {
        if let Some(switch) = self.switches.get_mut(index) {
            switch.checked = checked;
        }
    }

    /// Selects `row`, as an app with keys of its own moves the selection;
    /// ignored for a row the card has not.
    pub fn set_selected(&mut self, row: ActionMenuRow) {
        let index = match row {
            ActionMenuRow::Command(at) => self.switches.len() + at,
            ActionMenuRow::Switch(at) => at,
        };
        if self.row(index) == Some(row) {
            self.selected = index;
        }
    }

    /// Where the card was drawn last, for what takes its place (a list
    /// one of its commands opens, drawn on the card); `None` before then.
    pub fn card_rect(&self) -> Option<Rect> {
        self.drawn_card
    }

    /// The switches, in order, with whether each is on.
    pub fn switches(&self) -> &[ActionMenuSwitch] {
        &self.switches
    }

    /// The row selected, if the card has any.
    pub fn selected(&self) -> Option<ActionMenuRow> {
        self.row(self.selected)
    }

    /// The keys typed toward a row's key, for a status bar to show.
    pub fn pending(&self) -> &str {
        &self.pending
    }

    /// The row at `index`, counting the switches first.
    fn row(&self, index: usize) -> Option<ActionMenuRow> {
        match index.checked_sub(self.switches.len()) {
            None => Some(ActionMenuRow::Switch(index)),
            Some(command) if command < self.commands.len() => Some(ActionMenuRow::Command(command)),
            Some(_) => None,
        }
    }

    /// The index of `row`, counting the switches first.
    fn index_of(&self, row: ActionMenuRow) -> usize {
        match row {
            ActionMenuRow::Command(index) => self.switches.len() + index,
            ActionMenuRow::Switch(index) => index,
        }
    }

    /// The keys that choose `row`.
    fn key_of(&self, row: ActionMenuRow) -> &str {
        match row {
            ActionMenuRow::Command(index) => &self.commands[index].key,
            ActionMenuRow::Switch(index) => &self.switches[index].key,
        }
    }

    /// Every row, top to bottom.
    fn rows(&self) -> impl Iterator<Item = ActionMenuRow> + '_ {
        (0..self.switches.len() + self.commands.len()).filter_map(|index| self.row(index))
    }

    /// Chooses `row`, selecting it.
    fn choose(&mut self, row: ActionMenuRow) -> ActionMenuResponse {
        self.selected = self.index_of(row);
        self.pending.clear();
        ActionMenuResponse::Activated(row)
    }

    /// Answers `key`: one every card answers alike, or a step toward a
    /// row's own key.
    fn press_key(&mut self, key: Key) -> ActionMenuResponse {
        match card_key(key) {
            Some(CardKey::Close) if !self.pending.is_empty() => {
                self.pending.clear();
                return ActionMenuResponse::Handled;
            }
            Some(CardKey::Close) => return ActionMenuResponse::Closed,
            Some(CardKey::Choose) if self.pending.is_empty() => {
                return match self.selected() {
                    Some(row) => self.choose(row),
                    None => ActionMenuResponse::Handled,
                };
            }
            Some(CardKey::Next) => {
                let last = (self.switches.len() + self.commands.len()).saturating_sub(1);
                self.selected = (self.selected + 1).min(last);
                return ActionMenuResponse::Handled;
            }
            Some(CardKey::Previous) => {
                self.selected = self.selected.saturating_sub(1);
                return ActionMenuResponse::Handled;
            }
            Some(CardKey::Choose) | None => {}
        }
        let typing = key.mods == Mods::NONE || key.mods == Mods::SHIFT;
        let KeyCode::Char(c) = key.code else {
            return ActionMenuResponse::Ignored;
        };
        if !typing {
            return ActionMenuResponse::Ignored;
        }
        self.pending.push(c);
        let whole = self.rows().find(|row| self.key_of(*row) == self.pending);
        if let Some(row) = whole {
            return self.choose(row);
        }
        let started = self
            .rows()
            .any(|row| self.key_of(row).starts_with(&self.pending));
        match started {
            true => ActionMenuResponse::Handled,
            false => {
                self.pending.clear();
                ActionMenuResponse::Ignored
            }
        }
    }

    /// The card's lines, top to bottom: the title, then each group of rows,
    /// headed when there are both.
    fn lines<'a>(&self, theme: &'a Theme) -> Vec<Line<'a>> {
        let mut lines = Vec::new();
        if !self.title.is_empty() {
            lines.push(Line::Title);
        }
        let both = !self.switches.is_empty() && !self.commands.is_empty();
        if both {
            lines.push(Line::Heading(&theme.strings.action_menu_switches));
        }
        lines.extend((0..self.switches.len()).map(|index| Line::Row(ActionMenuRow::Switch(index))));
        if both {
            lines.push(Line::Space);
            lines.push(Line::Heading(&theme.strings.action_menu_commands));
        }
        lines
            .extend((0..self.commands.len()).map(|index| Line::Row(ActionMenuRow::Command(index))));
        lines
    }

    /// How wide the widest key is, in pixels, in the theme's label font.
    fn key_width(&self, frame: &Frame, theme: &Theme) -> f32 {
        self.rows()
            .map(|row| label_width(frame, theme, self.key_of(row)))
            .fold(0.0, f32::max)
    }

    /// Where what follows a row's key starts, past the widest key and the
    /// gap after it, from the key's start.
    fn after_key(&self, frame: &Frame, theme: &Theme) -> f32 {
        (self.key_width(frame, theme) + KEY_GAP_SPACES * label_space(frame, theme)).round()
    }

    /// How wide `row` is past its key and the gap after it, in pixels: its
    /// mark, for a switch, and its label.
    fn row_width(&self, frame: &Frame, theme: &Theme, row: ActionMenuRow) -> f32 {
        let mark = match row {
            ActionMenuRow::Command(_) => 0.0,
            ActionMenuRow::Switch(_) => mark_width(frame, theme),
        };
        mark + styled_label_width(frame, theme, &self.row_label(frame, theme, row)).ceil()
    }

    /// What `row` says after its key and mark: its label, cut to the
    /// widest a label is shown, and for a switch its flag after it, lit
    /// while the switch is on.
    fn row_label(&self, frame: &Frame, theme: &Theme, row: ActionMenuRow) -> StyledText {
        let foreground = TextColor::Token(ThemeToken::Foreground);
        let most = MAX_LABEL_SPACES * label_space(frame, theme);
        let cut = |label: &str| {
            let label = StyledText::plain(label, foreground).with_ellipsis();
            fit_label(frame, theme, &label, most)
        };
        match row {
            ActionMenuRow::Command(index) => cut(&self.commands[index].label),
            ActionMenuRow::Switch(index) => {
                let switch = &self.switches[index];
                let mut line = cut(&switch.label);
                if let Some(text) = &switch.flag {
                    let flag = TextColor::Token(match switch.checked {
                        true => ThemeToken::Accent,
                        false => ThemeToken::Muted,
                    });
                    line.push(Span::new(format!(" {}", flag_text(text)), flag));
                }
                line
            }
        }
    }

    /// Draws `row` on the line starting at `origin`, inside `clip`.
    fn draw_row(
        &self,
        frame: &mut Frame,
        row: ActionMenuRow,
        origin: Point,
        clip: Rect,
        theme: &Theme,
    ) {
        let metrics = frame.cell_metrics();
        let key = StyledText::plain(self.key_of(row), TextColor::Token(ThemeToken::Accent));
        draw_styled_label(frame, theme, &key, origin, clip);
        let mut label_x = origin.x + self.after_key(frame, theme);
        if let ActionMenuRow::Switch(index) = row {
            let switch = &self.switches[index];
            let size = (metrics.height * MARK_SHARE).round();
            let y = (origin.y + (metrics.height - size) / 2.0).round();
            let mark = Rect::new(label_x.round(), y, size, size);
            match switch.kind {
                SwitchKind::Checkbox => draw_check_box(
                    frame,
                    mark,
                    switch.checked,
                    theme.accent,
                    theme.raised,
                    theme,
                ),
                SwitchKind::Radio => {
                    let edge = match switch.checked {
                        true => theme.accent,
                        false => theme.border,
                    };
                    draw_radio_dot(frame, mark, switch.checked, edge, theme.raised);
                }
            }
            label_x += mark_width(frame, theme);
        }
        let label = self.row_label(frame, theme, row);
        draw_styled_label(frame, theme, &label, Point::new(label_x, origin.y), clip);
    }
}

impl Widget for ActionMenu {
    type Output = ();
    type Response = ActionMenuResponse;

    /// Takes the card's keys and clicks on its rows.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> ActionMenuResponse {
        let response = match input {
            Input::Key(key) => self.press_key(*key),
            Input::PointerMoved(point) if self.grab.is_some() => {
                if let Some((origin, offset)) = self.grab {
                    self.offset =
                        Point::new(offset.x + point.x - origin.x, offset.y + point.y - origin.y);
                }
                ActionMenuResponse::Handled
            }
            Input::PointerMoved(point) => {
                let hovered = self.drawn.iter().find(|(rect, _)| rect.contains(*point));
                match hovered.map(|(_, row)| *row) {
                    Some(row) if self.selected() != Some(row) => {
                        self.set_selected(row);
                        ActionMenuResponse::Handled
                    }
                    Some(_) => ActionMenuResponse::Handled,
                    None => ActionMenuResponse::Ignored,
                }
            }
            Input::PointerButton(button) if !button.pressed && self.grab.is_some() => {
                self.grab = None;
                ActionMenuResponse::Handled
            }
            Input::PointerButton(button)
                if button.pressed && button.button == PointerButton::Left =>
            {
                let point = button.position;
                let hit = self.drawn.iter().find(|(rect, _)| rect.contains(point));
                match hit.map(|(_, row)| *row) {
                    Some(row) => self.choose(row),
                    None if self.drawn_title.is_some_and(|title| title.contains(point)) => {
                        self.grab = Some((point, self.offset));
                        ActionMenuResponse::Handled
                    }
                    None if self.drawn_card.is_some_and(|card| card.contains(point)) => {
                        ActionMenuResponse::Handled
                    }
                    None if self.drawn_card.is_some() => ActionMenuResponse::Closed,
                    None => ActionMenuResponse::Ignored,
                }
            }
            Input::PointerButton(_)
            | Input::PointerLeft
            | Input::Wheel(_)
            | Input::KeyReleased(_)
            | Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::TextDropped(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_) => ActionMenuResponse::Ignored,
        };
        if !response.is_ignored() {
            cx.request_redraw();
        }
        response
    }

    /// Draws the card in the overlay, centered in `area`.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let metrics = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        let inset = Popup::inset(&theme.shape, scale_factor);
        let padding_y = logical(PADDING_Y, scale_factor);
        let lines = self.lines(theme);
        let space = label_space(frame, theme);
        let after_key = self.after_key(frame, theme);
        let rows = self
            .rows()
            .map(|row| after_key + self.row_width(frame, theme, row));
        let headings = lines.iter().filter_map(|line| match line {
            Line::Heading(heading) => {
                Some(styled_label_width(frame, theme, &heading_label(heading, theme)).ceil())
            }
            Line::Row(_) | Line::Space | Line::Title => None,
        });
        let title = frame
            .paragraph_width(&frame_title(&self.title, theme))
            .ceil();
        let widest = rows.chain(headings).chain([title]).fold(0.0, f32::max);
        let (share_x, share_y) = self.area_share.unwrap_or((0.0, 0.0));
        let width = (widest + 2.0 * EDGE_SPACES * space + 2.0 * inset)
            .ceil()
            .max((area.width * share_x).round())
            .max(self.size_floor.0)
            .min(area.width);
        // A row has the shape's room above and below its text; the title is
        // a header strip; a heading or a space is a line.
        let pad = (f32::from(theme.shape.row_padding) * scale_factor as f32).round();
        let header_height = frame_header_height(&MeasureCx::new(frame, theme));
        let line_height = |line: &Line<'_>| match line {
            Line::Row(_) => metrics.height + 2.0 * pad,
            Line::Title => header_height,
            Line::Heading(_) | Line::Space => metrics.height,
        };
        let lines_height: f32 = lines.iter().map(line_height).sum();
        let height = (lines_height + 2.0 * (padding_y + inset))
            .max((area.height * share_y).round())
            .max(self.size_floor.1)
            .min(area.height);
        self.size_floor = (width, height);
        let x = (area.x + (area.width - width) / 2.0 + self.offset.x).round();
        let y = (area.y + (area.height - height) / 2.0 + self.offset.y).round();
        let popup = Popup::with_rect(Rect::new(x, y, width, height));
        self.drawn_card = Some(popup.rect());
        let style = theme
            .shape
            .floating_box(theme.raised, theme.border, scale_factor);
        let content = popup.content(&theme.shape, scale_factor);
        let left = content.x + (EDGE_SPACES * space).round();
        let selected = self.selected();
        let mut drawn = Vec::new();
        let mut drawn_title = None;
        frame.overlay(|frame| {
            let open = frame.open_box(popup.rect(), &style);
            let mut top = content.y + padding_y;
            for line in &lines {
                let height = line_height(line);
                let origin = Point::new(left, top);
                match *line {
                    Line::Heading(heading) => {
                        let heading = heading_label(heading, theme);
                        draw_styled_label(frame, theme, &heading, origin, content);
                    }
                    Line::Row(row) => {
                        let band = Rect::new(content.x, top, content.width, height);
                        let state = Interaction {
                            selected: selected == Some(row),
                            ..Interaction::default()
                        };
                        let scale_factor = frame.scale_factor();
                        frame.draw_look(
                            theme.shape.highlight_band(band, scale_factor),
                            &theme.look(Role::Item, state, scale_factor),
                        );
                        let text_at = Point::new(left, top + pad);
                        self.draw_row(frame, row, text_at, content, theme);
                        drawn.push((band, row));
                    }
                    Line::Space => {}
                    Line::Title => {
                        let strip = popup.header_strip(&theme.shape, scale_factor, height);
                        drawn_title = Some(strip);
                        // Every popup's header: its title, as a picker's.
                        let title = frame_title(&self.title, theme);
                        let parts = FrameParts {
                            popup: popup.rect(),
                            strip,
                            ..FrameParts::default()
                        };
                        let header = FrameHeader::new(frame, theme, &title);
                        draw_frame_header(frame, theme, &parts, &header);
                    }
                }
                top += height;
            }
            frame.close_box(open);
        });
        self.drawn = drawn;
        self.drawn_title = drawn_title;
    }
}

// ========================================================================
// ActionMenuCommand Implementations
// ========================================================================

impl ActionMenuCommand {
    /// A command chosen by typing `key`, doing what `label` says.
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
        }
    }
}

// ========================================================================
// ActionMenuSwitch Implementations
// ========================================================================

impl ActionMenuSwitch {
    /// A check box switch, off, chosen by typing `key`, changing what
    /// `label` says.
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            checked: false,
            flag: None,
            key: key.into(),
            kind: SwitchKind::Checkbox,
            label: label.into(),
        }
    }

    /// This switch drawn as a radio dot, one of several of which one is on.
    pub fn radio(self) -> Self {
        Self {
            kind: SwitchKind::Radio,
            ..self
        }
    }

    /// This switch on or off.
    pub fn with_checked(self, checked: bool) -> Self {
        Self { checked, ..self }
    }

    /// This switch passing `flag` when it is on, shown after its label.
    pub fn with_flag(self, flag: impl Into<String>) -> Self {
        Self {
            flag: Some(flag.into()),
            ..self
        }
    }
}

// ========================================================================
// ActionMenuResponse Implementations
// ========================================================================

impl Response for ActionMenuResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// Free Functions
// ========================================================================

/// What `key` does in any action menu, if it is one of the keys every card
/// answers alike; `None` for a key toward a row's own.
fn card_key(key: Key) -> Option<CardKey> {
    match (key.mods, key.code) {
        (Mods::NONE, KeyCode::Enter | KeyCode::Char(' ')) => Some(CardKey::Choose),
        (Mods::NONE, KeyCode::Esc) | (Mods::CTRL, KeyCode::Char('g')) => Some(CardKey::Close),
        (Mods::NONE, KeyCode::Down) | (Mods::CTRL, KeyCode::Char('n')) => Some(CardKey::Next),
        (Mods::NONE, KeyCode::Up) | (Mods::CTRL, KeyCode::Char('p')) => Some(CardKey::Previous),
        _ => None,
    }
}

/// A group's `heading`, muted and stressed as `theme` stresses.
fn heading_label(heading: &str, theme: &Theme) -> StyledText {
    let muted = TextColor::Token(ThemeToken::Muted);
    StyledText::new().with(Span::new(heading, muted).emphasized(theme.emphasis))
}

/// How wide a switch's mark is with the gap after it, in pixels.
fn mark_width(frame: &Frame, theme: &Theme) -> f32 {
    let size = (frame.cell_metrics().height * MARK_SHARE).round();
    size + (LABEL_GAP_SPACES * label_space(frame, theme)).round()
}

/// A switch's `flag` as it is shown after the label: `(--all)`.
fn flag_text(flag: &str) -> String {
    format!("({flag})")
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;
    use crate::base::color::Rgba;
    use crate::input::event::ButtonInput;
    use crate::testing::TestWindow;

    fn commit() -> ActionMenu {
        ActionMenu::new(
            "Commit",
            vec![
                ActionMenuSwitch::new("-a", "Stage all modified files")
                    .with_flag("--all")
                    .with_checked(true),
                ActionMenuSwitch::new("-e", "Allow empty commit").with_flag("--allow-empty"),
            ],
            vec![
                ActionMenuCommand::new("c", "Commit"),
                ActionMenuCommand::new("a", "Amend"),
            ],
        )
    }

    fn send(window: &mut TestWindow, card: &mut ActionMenu, input: Input) -> ActionMenuResponse {
        window.send(&input, |input, cx| card.handle(input, cx))
    }

    fn key(code: KeyCode, mods: Mods) -> Input {
        Input::Key(Key::new(code, mods))
    }

    fn char(c: char) -> Input {
        key(KeyCode::Char(c), Mods::NONE)
    }

    #[test]
    fn test_a_proportional_card_is_as_wide_as_its_measured_rows_not_their_characters() {
        let mut frame = offscreen::plain_frame(800, 400);
        let theme = Theme::dark();
        let narrow = "il".repeat(20);
        let mut card = ActionMenu::new("", Vec::new(), vec![ActionMenuCommand::new("c", &narrow)]);
        let bounds = frame.bounds();
        card.draw(&mut frame, bounds, &theme);
        let width = card.drawn_card.expect("drawn").width;
        let row = ActionMenuRow::Command(0);
        let measured = card.after_key(&frame, &theme) + card.row_width(&frame, &theme, row);
        assert!(width >= measured, "holds its row: {width} < {measured}");
        let characters = (1 + narrow.len()) as f32 * frame.cell_metrics().width;
        assert!(
            width < characters,
            "narrow glyphs take less: {width} >= {characters}"
        );
    }

    #[test]
    fn test_a_long_label_is_cut_to_the_widest_a_label_is_shown() {
        let frame = offscreen::plain_frame(800, 400);
        let theme = Theme::dark();
        let card = ActionMenu::new(
            "",
            Vec::new(),
            vec![ActionMenuCommand::new("c", "W".repeat(500))],
        );
        let label = card.row_label(&frame, &theme, ActionMenuRow::Command(0));
        let most = MAX_LABEL_SPACES * label_space(&frame, &theme);
        assert!(styled_label_width(&frame, &theme, &label) <= most);
        assert!(label.width() < 500, "cut");
    }

    #[test]
    fn test_a_rows_whole_key_chooses_it_and_a_key_no_row_starts_with_is_ignored() {
        let mut window = TestWindow::new(400, 300);
        let mut card = commit();
        assert_eq!(
            send(&mut window, &mut card, char('-')),
            ActionMenuResponse::Handled
        );
        assert_eq!(card.pending(), "-");
        assert_eq!(
            send(&mut window, &mut card, char('e')),
            ActionMenuResponse::Activated(ActionMenuRow::Switch(1))
        );
        assert_eq!(card.pending(), "");
        assert_eq!(
            card.selected(),
            Some(ActionMenuRow::Switch(1)),
            "chosen is selected"
        );
        assert_eq!(
            send(&mut window, &mut card, char('a')),
            ActionMenuResponse::Activated(ActionMenuRow::Command(1)),
            "a alone is Amend, not the start of -a"
        );
        assert_eq!(
            send(&mut window, &mut card, char('z')),
            ActionMenuResponse::Ignored
        );
        assert_eq!(card.pending(), "", "a key no row has is dropped");
    }

    #[test]
    fn test_the_selection_walks_both_groups_and_stops_at_the_ends() {
        let mut window = TestWindow::new(400, 300);
        let mut card = commit();
        send(&mut window, &mut card, key(KeyCode::Up, Mods::NONE));
        assert_eq!(card.selected(), Some(ActionMenuRow::Switch(0)));
        for _ in 0..2 {
            send(&mut window, &mut card, key(KeyCode::Char('n'), Mods::CTRL));
        }
        assert_eq!(
            card.selected(),
            Some(ActionMenuRow::Command(0)),
            "into the commands"
        );
        for _ in 0..5 {
            send(&mut window, &mut card, key(KeyCode::Down, Mods::NONE));
        }
        assert_eq!(card.selected(), Some(ActionMenuRow::Command(1)), "no wrap");
        assert_eq!(
            send(&mut window, &mut card, char(' ')),
            ActionMenuResponse::Activated(ActionMenuRow::Command(1))
        );
    }

    #[test]
    fn test_escape_drops_a_pending_key_before_it_closes() {
        let mut window = TestWindow::new(400, 300);
        let mut card = commit();
        send(&mut window, &mut card, char('-'));
        let escape = key(KeyCode::Esc, Mods::NONE);
        assert_eq!(
            send(&mut window, &mut card, escape),
            ActionMenuResponse::Handled
        );
        assert_eq!(card.pending(), "");
        assert_eq!(
            send(&mut window, &mut card, key(KeyCode::Char('g'), Mods::CTRL)),
            ActionMenuResponse::Closed
        );
    }

    #[test]
    fn test_headings_show_only_when_there_are_switches_and_commands() {
        let theme = Theme::dark();
        let lines = commit().lines(&theme);
        assert_eq!(lines.len(), 1 + 1 + 2 + 1 + 1 + 2);
        let commands = ActionMenu::new("", Vec::new(), vec![ActionMenuCommand::new("c", "Commit")]);
        assert_eq!(
            commands.lines(&theme),
            [Line::Row(ActionMenuRow::Command(0))]
        );
    }

    #[test]
    fn test_a_click_on_a_drawn_row_chooses_it_and_the_selected_row_is_lit() {
        let theme = Theme::dark();
        let mut card = commit();
        let Some(snapshot) = offscreen::render(400, 300, |frame| {
            frame.clear(Rgba::from(theme.background));
            card.draw(frame, frame.bounds(), &theme);
        }) else {
            return;
        };
        let (first, _) = card.drawn[0];
        let right = first.x + first.width - 6.0;
        snapshot.assert_pixel(
            right,
            first.y + 2.0,
            theme.selection,
            "the first row is lit",
        );
        let (amend, row) = card.drawn[3];
        assert_eq!(row, ActionMenuRow::Command(1));
        snapshot.assert_pixel(right, amend.y + 2.0, theme.raised, "the others are not");
        let mut window = TestWindow::new(400, 300);
        let at = Point::new(amend.x + 4.0, amend.y + 4.0);
        let click = Input::PointerButton(ButtonInput::press(PointerButton::Left, at));
        assert_eq!(
            send(&mut window, &mut card, click),
            ActionMenuResponse::Activated(ActionMenuRow::Command(1))
        );
    }

    #[test]
    fn test_the_app_moves_the_selection_and_the_title_moves_the_card() {
        let mut card = ActionMenu::new(
            "Push",
            vec![ActionMenuSwitch::new("-f", "Force")],
            vec![ActionMenuCommand::new("p", "Push")],
        );
        card.set_selected(ActionMenuRow::Command(0));
        assert_eq!(card.selected(), Some(ActionMenuRow::Command(0)));
        card.set_selected(ActionMenuRow::Command(5));
        assert_eq!(
            card.selected(),
            Some(ActionMenuRow::Command(0)),
            "no such row"
        );
        let mut window = crate::testing::TestWindow::new(800, 600);
        let area = Rect::new(0.0, 0.0, 800.0, 600.0);
        card.draw(&mut window.frame(), area, &Theme::dark());
        let before = card.drawn_card.expect("drawn");
        let title = card.drawn_title.expect("a title line");
        let (x, y) = (title.x + 4.0, title.y + 2.0);
        let press = |x: f32, y: f32, pressed: bool| {
            let input =
                crate::input::event::ButtonInput::press(PointerButton::Left, Point::new(x, y));
            Input::PointerButton(crate::input::event::ButtonInput { pressed, ..input })
        };
        for input in [
            press(x, y, true),
            Input::PointerMoved(Point::new(x + 25.0, y + 10.0)),
            press(x + 25.0, y + 10.0, false),
        ] {
            window.send(&input, |input, cx| card.handle(input, cx));
        }
        card.draw(&mut window.frame(), area, &Theme::dark());
        let after = card.drawn_card.expect("drawn");
        assert_eq!((after.x, after.y), (before.x + 25.0, before.y + 10.0));
        let row = card.drawn[0].0;
        let over = Input::PointerMoved(Point::new(row.x + 2.0, row.y + 2.0));
        window.send(&over, |input, cx| card.handle(input, cx));
        assert_eq!(
            card.selected(),
            Some(card.drawn[0].1),
            "the row under the pointer"
        );
        assert_eq!(card.card_rect(), card.drawn_card);
        let outside = window.send(&press(2.0, 2.0, true), |input, cx| card.handle(input, cx));
        assert_eq!(outside, ActionMenuResponse::Closed);
    }

    #[test]
    fn test_the_card_keeps_the_size_it_grew_to() {
        let mut card = ActionMenu::new(
            "t",
            vec![],
            vec![ActionMenuCommand::new("p", "A long label to show")],
        );
        let mut frame = crate::app::offscreen::plain_frame(800, 600);
        let area = Rect::new(0.0, 0.0, 800.0, 600.0);
        card.draw(&mut frame, area, &Theme::dark());
        let wide = card.drawn_card.expect("drawn");
        card.commands = vec![ActionMenuCommand::new("p", "Short")];
        card.draw(&mut frame, area, &Theme::dark());
        assert_eq!(card.drawn_card.expect("drawn").width, wide.width);
    }

    #[test]
    fn test_an_area_share_makes_every_menu_one_size() {
        let area = Rect::new(0.0, 0.0, 800.0, 600.0);
        let drawn = |commands: Vec<ActionMenuCommand>| {
            let mut card = ActionMenu::new("t", vec![], commands).with_area_share(0.7, 0.6);
            let mut frame = crate::app::offscreen::plain_frame(800, 600);
            card.draw(&mut frame, area, &Theme::dark());
            card.drawn_card.expect("drawn")
        };
        let few = drawn(vec![ActionMenuCommand::new("p", "Push")]);
        let many = drawn(
            (0..8)
                .map(|at| ActionMenuCommand::new(format!("{at}"), "A command with a label"))
                .collect(),
        );
        assert_eq!(few, many);
        assert_eq!((few.width, few.height), (560.0, 360.0));
        let tall = drawn(
            (0..60)
                .map(|at| ActionMenuCommand::new(format!("{at}"), "Row"))
                .collect(),
        );
        assert!(tall.height > few.height, "rows that would not fit grow it");
    }
}
