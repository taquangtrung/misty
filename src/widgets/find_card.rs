//! [`FindCard`]: the small card a search is typed on, hung from the top
//! right corner of the area being searched, as an editor's find box is: a
//! label naming the search (its direction, `/` or `?`), a [`TextField`]
//! holding the query and how many matches it found, and a button for how
//! the case of letters counts.
//!
//! The card is closed until the app opens it ([`FindCard::open`]). While a
//! search is typed it takes the keys of a text field, and:
//!
//! - Enter ends the typing ([`FindCardResponse::Submitted`]) and leaves the
//!   card resting: it still shows the query and the count, but takes no
//!   keys, so the app's own step through the matches. The app closes it
//!   ([`FindCard::close`]) right then, or when the search ends;
//! - Esc closes it ([`FindCardResponse::Cancelled`]);
//! - Up, Ctrl+P, and Alt+P recall an older submitted query, and Down,
//!   Ctrl+N, and Alt+N a newer one, past the newest what was being typed;
//! - Tab goes to the case button, where Space and Enter cycle the case, and
//!   Shift+Tab goes back.
//!
//! The card takes only the presses that land on it: one outside reaches
//! what is under it, and the app says what it means for the search
//! ([`FindCard::submit`], [`FindCard::close`], or nothing). A press on the
//! query of a resting card types on.
//!
//! The app does the search, with [`find_matches`](super::find_matches) for
//! its own rows or a widget's own search
//! ([`CodeView::set_find`](super::CodeView::set_find)).

use std::mem;
use std::time::Instant;

use accesskit::{Action, Node, Role};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::cursor::CursorIcon;
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::styled::{Span, StyledText, TextColor};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::Input;
use super::super::render::icon::{Icon, logical};
use super::super::render::layout::{Extent, Length, TextUnit};
use super::button::{Button, ButtonResponse, ButtonVariant};
use super::find::FindCase;
use super::label::{draw_styled_label, styled_label_width};
use super::popup::{Popup, PopupSide};
use super::text_field::{TextField, TextFieldResponse};

// ========================================================================
// Constants
// ========================================================================

/// How wide the card is unless told otherwise ([`FindCard::with_width`]),
/// in [`label_space`](super::label::label_space) units, and the least it
/// shrinks to in a narrow area before the area clips it instead.
const WIDTH_SPACES: f32 = 40.0;
const MIN_WIDTH_SPACES: f32 = 16.0;

/// How far in from the area's top and right edges the card hangs, in
/// logical pixels.
const EDGE_GAP: f32 = 6.0;

/// The room around the card's contents, and between its parts, in
/// [`label_space`](super::label::label_space) units.
const PAD_SPACES: f32 = 0.6;
const GAP_SPACES: f32 = 0.5;

/// How many submitted queries the card keeps.
const HISTORY_LIMIT: usize = 100;

/// The child of the card's id its case button is described as.
const CASE_NODE: u64 = 1;

// ========================================================================
// Data Structures
// ========================================================================

/// The find card of an area being searched. The app owns it, hands it the
/// window's inputs while it is open, and draws it over the area each frame.
///
/// ```
/// use misty::widgets::{FindCard, FindCardResponse, FindCase};
/// use misty::{EventCx, Input, Widget};
///
/// /// Hands `input` to the card, returning what to search for if it changed.
/// fn handle(
///     card: &mut FindCard,
///     input: &Input,
///     cx: &mut EventCx<'_>,
/// ) -> Option<(String, FindCase)> {
///     match card.handle(input, cx) {
///         FindCardResponse::Changed | FindCardResponse::CaseChanged(_) => {
///             Some((card.query().to_owned(), card.case()))
///         }
///         FindCardResponse::Cancelled => Some((String::new(), card.case())),
///         _ => None,
///     }
/// }
/// ```
#[derive(Clone, Debug)]
pub struct FindCard {
    /// How the case of letters counts.
    case: FindCase,
    /// The button cycling the case.
    case_button: Button,
    /// Where the card was drawn last, or `None` before it was and while it
    /// is closed.
    drawn: Option<Rect>,
    /// The query, and how many matches it found.
    field: TextField,
    /// Whether the app gave the card the keyboard.
    focused: bool,
    /// The queries submitted, the latest first, each once.
    history: Vec<String>,
    /// What names the search: its direction, `/` or `?`.
    label: String,
    /// The recalled query shown, or `None` while the user's own is.
    recalled: Option<Recalled>,
    /// Whether it has the case button, the app's search following the case.
    shows_case: bool,
    /// How far the search is.
    stage: Stage,
    /// How wide it is, as the app asked; `None` for [`WIDTH_SPACES`] text
    /// units.
    width: Option<Extent>,
}

/// What became of an input offered to a [`FindCard`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FindCardResponse {
    /// Esc closed the card: the search is given up.
    Cancelled,
    /// The case of letters now counts so: search again.
    CaseChanged(FindCase),
    /// The query changed: search for [`FindCard::query`].
    Changed,
    /// The card used the input; nothing under it should take it.
    Handled,
    /// The input was not the card's.
    Ignored,
    /// A press on the query of a resting card has it typed on again.
    Resumed,
    /// Enter ended the typing, and the card rests: close it, or leave it up
    /// while the user steps through the matches.
    Submitted,
}

/// How far a [`FindCard`]'s search is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stage {
    /// It is not shown.
    Closed,
    /// It shows a search already typed, and takes no keys.
    Resting,
    /// A search is being typed on it, with the keyboard on this part.
    Typing(Part),
}

/// A part of a [`FindCard`] that takes the keyboard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Part {
    /// The button cycling the case.
    Case,
    /// The query.
    Query,
}

/// A query recalled from a [`FindCard`]'s history.
#[derive(Clone, Debug)]
struct Recalled {
    /// Its place in the history.
    index: usize,
    /// What was being typed before the first was recalled.
    typed: String,
}

/// Which way a key goes through a [`FindCard`]'s history.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RecallStep {
    /// Toward the latest query, and past it to what was being typed.
    Newer,
    /// Toward the oldest query.
    Older,
}

// ========================================================================
// FindCard Implementations
// ========================================================================

impl FindCard {
    // --------------------------------------------------------------------
    // Building
    // --------------------------------------------------------------------

    /// A closed card naming its search `label`.
    pub fn new(label: impl Into<String>) -> Self {
        let mut card = Self {
            case: FindCase::default(),
            case_button: Button::icon(Icon::CaseSensitive)
                .compact()
                .with_variant(ButtonVariant::Ghost)
                .with_own_ring()
                .toggle(false),
            drawn: None,
            field: TextField::new().with_frame(),
            focused: false,
            history: Vec::new(),
            label: String::new(),
            recalled: None,
            shows_case: true,
            stage: Stage::Closed,
            width: None,
        };
        card.set_label(&label.into());
        card
    }

    /// This card `width` wide, rather than 40 text units: narrower only
    /// where the area is, down to a least width. [`Extent::Fraction`] is a
    /// share of the area being searched; [`Extent::Auto`] spans it.
    pub fn with_width(self, width: Extent) -> Self {
        Self {
            width: Some(width),
            ..self
        }
    }

    /// This card with its query on the cell grid, as code is.
    pub fn with_monospace_font(self) -> Self {
        Self {
            field: self.field.with_monospace_font(),
            ..self
        }
    }

    // --------------------------------------------------------------------
    // Opening
    // --------------------------------------------------------------------

    /// Opens the card for a new search, nothing typed yet, with the
    /// keyboard. Ask for a redraw after this and what follows.
    pub fn open(&mut self) {
        self.open_with("");
    }

    /// Opens the card for a new search as [`FindCard::open`] does, with
    /// `query` typed and selected: the text selected in the area, or the
    /// last search.
    pub fn open_with(&mut self, query: &str) {
        self.show_query(query);
        self.field.select_all();
        self.type_on(Part::Query);
    }

    /// Shows a search typed earlier, `label` naming it, with the card
    /// resting: for an app where each page has a search of its own, when
    /// another one comes to the front. It does not join the history.
    pub fn show(&mut self, label: &str, query: &str) {
        self.set_label(label);
        self.show_query(query);
        self.rest();
    }

    /// Ends the typing as Enter does: the query joins the history, unless
    /// it is empty, and the card rests. For an app where a press outside
    /// the card, or a command, means that. Does nothing unless a search is
    /// being typed.
    pub fn submit(&mut self) {
        if !self.is_typing() {
            return;
        }
        let query = self.field.text().to_owned();
        if !query.is_empty() {
            self.history.retain(|kept| *kept != query);
            self.history.insert(0, query);
            self.history.truncate(HISTORY_LIMIT);
        }
        self.rest();
    }

    /// Hides the card, whose query does not join the history.
    pub fn close(&mut self) {
        self.stage = Stage::Closed;
        self.drawn = None;
        self.recalled = None;
        self.pass_focus();
    }

    /// Shows `query` as the app's state says it is now, and has it typed on
    /// or rest (`resting`), or as the user left it for `None`; for a card
    /// whose keyboard the focus tree gives.
    pub(crate) fn follow(&mut self, query: &str, resting: Option<bool>) {
        if self.field.text() != query {
            self.show_query(query);
        }
        let rests = resting.unwrap_or(self.stage == Stage::Resting);
        if rests != (self.stage == Stage::Resting) || !self.is_open() {
            self.stage = match rests {
                true => Stage::Resting,
                false => Stage::Typing(Part::Query),
            };
            self.pass_focus();
        }
    }

    /// Whether the card shows, typed on or resting.
    pub fn is_open(&self) -> bool {
        self.stage != Stage::Closed
    }

    /// Whether a search is being typed on the card, so it takes keys while
    /// it has the keyboard.
    pub fn is_typing(&self) -> bool {
        matches!(self.stage, Stage::Typing(_))
    }

    // --------------------------------------------------------------------
    // The search
    // --------------------------------------------------------------------

    /// What is searched for: what the user has typed so far.
    pub fn query(&self) -> &str {
        self.field.text()
    }

    /// Names the search `label`, such as when its direction turns.
    pub fn set_label(&mut self, label: &str) {
        if self.label != label {
            label.clone_into(&mut self.label);
            self.field = mem::take(&mut self.field).with_label(label);
        }
    }

    /// Shows `count`, how many matches the search found in the app's words
    /// (`3 of 12`), at the query's right, or nothing for `None`.
    pub fn set_count(&mut self, count: Option<&str>) {
        self.field.set_status(count.unwrap_or_default());
    }

    /// How the case of letters counts, for
    /// [`find_matches`](super::find_matches).
    pub fn case(&self) -> FindCase {
        self.case
    }

    /// Has the case of letters count as `case`, as the app saved it.
    pub fn set_case(&mut self, case: FindCase) {
        self.case = case;
    }

    /// Goes to the next case, as the card's button does, for an app's
    /// command: smart, sensitive, insensitive, and round again. It lasts
    /// while the card is closed. Returns the new one, to search again with;
    /// the same one while the card has no case button.
    pub fn cycle_case(&mut self) -> FindCase {
        if self.shows_case {
            self.case = self.case.next();
        }
        self.case
    }

    /// Has the card show its case button (`true`, as a new card does), or
    /// not, for a search the case is no choice in: of bytes or numbers, or
    /// by an engine with a rule of its own. The query then takes the
    /// button's room, and the user cannot change the case.
    pub fn set_case_button(&mut self, shows: bool) {
        self.shows_case = shows;
        if !shows && self.stage == Stage::Typing(Part::Case) {
            self.stage = Stage::Typing(Part::Query);
            self.pass_focus();
        }
    }

    /// The queries submitted, the latest first, for the app to save.
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Recalls `history`, the latest first, in place of the queries
    /// submitted so far: what the app saved, or shares with its other
    /// prompts. The 100 latest are kept.
    pub fn set_history(&mut self, history: impl IntoIterator<Item = impl Into<String>>) {
        self.history = history
            .into_iter()
            .map(Into::into)
            .take(HISTORY_LIMIT)
            .collect();
        self.recalled = None;
    }

    // --------------------------------------------------------------------
    // Where it is
    // --------------------------------------------------------------------

    /// Where the card was drawn last, or `None` while it is closed.
    pub fn rect(&self) -> Option<Rect> {
        self.drawn
    }

    /// Whether `point` is on the card as last drawn.
    pub fn contains(&self, point: Point) -> bool {
        self.drawn.is_some_and(|rect| rect.contains(point))
    }

    /// The caret's cell in the last frame, for
    /// [`ImeFocus::follow`](crate::ImeFocus::follow) while the query has
    /// the keyboard; `None` when it does not.
    pub fn cursor_area(&self) -> Option<Rect> {
        match self.has_keyboard(Part::Query) {
            true => self.field.cursor_area(),
            false => None,
        }
    }

    /// Where the case button was drawn and what it says, while the pointer
    /// is over it, as [`Button::tooltip_hover`] says.
    pub fn tooltip_hover(&self) -> Option<(Rect, &str)> {
        self.drawn
            .filter(|_| self.shows_case)
            .and_then(|_| self.case_button.tooltip_hover())
    }

    /// Where the case button was drawn and what it says, pointed at or not;
    /// `None` without one.
    pub(crate) fn case_tip(&self) -> Option<(Rect, String)> {
        self.drawn.filter(|_| self.shows_case)?;
        Some((
            self.case_button.drawn()?,
            self.case_button.tooltip()?.to_owned(),
        ))
    }

    /// Describes the card as last drawn to screen readers: as `id` a search
    /// box named by its label, holding the query and described by the
    /// count, and as a child of `id` the case button, if any. Nothing while it is
    /// closed.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        if self.drawn.is_none() {
            return;
        }
        self.field.access_as(frame, id, Role::SearchInput);
        // Named by the case alone: pressed in or not would say it twice.
        if let Some((rect, name)) = self.case_tip() {
            let mut button = Node::new(Role::Button);
            button.set_label(name);
            button.add_action(Action::Click);
            frame.access(id.child(CASE_NODE), rect, button);
        }
    }

    /// Does what a screen reader's `action` on the card described as `id`
    /// asks.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> FindCardResponse {
        if !self.is_open() {
            return FindCardResponse::Ignored;
        }
        let pressed = match self.shows_case {
            true => self
                .case_button
                .access_action(id.child(CASE_NODE), action.clone()),
            false => ButtonResponse::Ignored,
        };
        match self.pressed_case(pressed) {
            FindCardResponse::Ignored => {
                let edited = self.field.access_action(id, action);
                self.edited(edited)
            }
            response => response,
        }
    }

    // --------------------------------------------------------------------
    // Input
    // --------------------------------------------------------------------

    /// Reacts to `key` while a search is typed on the card and it has the
    /// keyboard.
    fn handle_key(&mut self, key: Key, cx: &mut EventCx<'_>) -> FindCardResponse {
        let Stage::Typing(part) = self.stage else {
            return FindCardResponse::Ignored;
        };
        if key == Key::new(KeyCode::Esc, Mods::NONE) {
            self.close();
            return FindCardResponse::Cancelled;
        }
        match part {
            Part::Case if key == Key::new(KeyCode::Tab, Mods::SHIFT) => {
                self.type_on(Part::Query);
                FindCardResponse::Handled
            }
            Part::Case => {
                let pressed = self.case_button.handle(&Input::Key(key), cx);
                self.pressed_case(pressed)
            }
            Part::Query if self.shows_case && key == Key::new(KeyCode::Tab, Mods::NONE) => {
                self.type_on(Part::Case);
                FindCardResponse::Handled
            }
            Part::Query if key == Key::new(KeyCode::Enter, Mods::NONE) => {
                self.submit();
                FindCardResponse::Submitted
            }
            Part::Query => match recall_step(key) {
                Some(step) => self.recall(step),
                None => {
                    let edited = self.field.handle_key(key, cx);
                    self.edited(edited)
                }
            },
        }
    }

    /// Reacts to `input`, which is no key: what lands on the card, and what
    /// goes on from there (a selection dragged past its edge).
    fn handle_pointer(&mut self, input: &Input, cx: &mut EventCx<'_>) -> FindCardResponse {
        let press = match input {
            Input::PointerButton(button) if button.pressed => Some(button.position),
            _ => None,
        };
        if press.is_some_and(|point| !self.contains(point)) {
            return FindCardResponse::Ignored;
        }
        let pressed = match self.shows_case {
            true => self.case_button.handle(input, cx),
            false => ButtonResponse::Ignored,
        };
        match self.pressed_case(pressed) {
            FindCardResponse::Ignored => {}
            response => return response,
        }
        let edited = self.field.handle(input, cx);
        let response = self.edited(edited);
        let Some(_) = press else {
            let over = matches!(input, Input::Wheel(_))
                && cx.pointer().is_some_and(|point| self.contains(point));
            return match response {
                FindCardResponse::Ignored if over => FindCardResponse::Handled,
                response => response,
            };
        };
        if edited != TextFieldResponse::Ignored {
            let rested = !self.is_typing();
            self.type_on(Part::Query);
            if rested && response == FindCardResponse::Handled {
                return FindCardResponse::Resumed;
            }
        }
        match response {
            FindCardResponse::Ignored => FindCardResponse::Handled,
            response => response,
        }
    }

    /// Shows the query `step` away in the history, older or newer.
    fn recall(&mut self, step: RecallStep) -> FindCardResponse {
        let shown = self.field.text();
        let at = self.recalled.as_ref().map(|recalled| recalled.index);
        let text = match step {
            RecallStep::Newer => {
                let Some(recalled) = &mut self.recalled else {
                    return FindCardResponse::Handled;
                };
                match recalled.index.checked_sub(1) {
                    Some(index) => {
                        recalled.index = index;
                        self.history[index].clone()
                    }
                    None => mem::take(&mut recalled.typed),
                }
            }
            RecallStep::Older => {
                // One already typed is passed over: it would seem to do
                // nothing.
                let from = at.map_or(0, |index| index + 1);
                let older = self.history.iter().enumerate().skip(from);
                let Some((index, query)) = older.into_iter().find(|(_, query)| *query != shown)
                else {
                    return FindCardResponse::Handled;
                };
                let query = query.clone();
                let typed = match self.recalled.take() {
                    Some(recalled) => recalled.typed,
                    None => shown.to_owned(),
                };
                self.recalled = Some(Recalled { index, typed });
                query
            }
        };
        if step == RecallStep::Newer && at == Some(0) {
            self.recalled = None;
        }
        self.field.set_text(&text);
        FindCardResponse::Changed
    }

    /// What the field's `response` means for the card: a query edited is
    /// the user's own, no longer one recalled.
    fn edited(&mut self, response: TextFieldResponse) -> FindCardResponse {
        match response {
            TextFieldResponse::Changed => {
                self.recalled = None;
                FindCardResponse::Changed
            }
            TextFieldResponse::Handled => FindCardResponse::Handled,
            TextFieldResponse::Ignored => FindCardResponse::Ignored,
        }
    }

    /// What the case button's `response` means for the card.
    fn pressed_case(&mut self, response: ButtonResponse) -> FindCardResponse {
        match response {
            ButtonResponse::Clicked | ButtonResponse::Toggled(_) => {
                FindCardResponse::CaseChanged(self.cycle_case())
            }
            ButtonResponse::Handled => FindCardResponse::Handled,
            ButtonResponse::Ignored => FindCardResponse::Ignored,
        }
    }

    // --------------------------------------------------------------------
    // Stages
    // --------------------------------------------------------------------

    /// Shows `query` as the user's own, its caret at its end; the same
    /// query keeps its caret.
    fn show_query(&mut self, query: &str) {
        self.recalled = None;
        if self.field.text() != query {
            self.field.set_text(query);
        }
    }

    /// Has a search typed on the card, with the keyboard on `part`.
    fn type_on(&mut self, part: Part) {
        self.stage = Stage::Typing(part);
        self.focused = true;
        self.pass_focus();
    }

    /// Leaves the card resting.
    fn rest(&mut self) {
        self.stage = Stage::Resting;
        self.recalled = None;
        self.pass_focus();
    }

    /// Whether `part` has the keyboard.
    fn has_keyboard(&self, part: Part) -> bool {
        self.focused && self.stage == Stage::Typing(part)
    }

    /// Tells each part whether it has the keyboard.
    fn pass_focus(&mut self) {
        let (case, query) = (
            self.has_keyboard(Part::Case),
            self.has_keyboard(Part::Query),
        );
        self.case_button.set_focused(case);
        self.field.set_focused(query);
    }

    /// Has the case button show the case, in `theme`'s words.
    fn show_case(&mut self, theme: &Theme) {
        let (name, tone) = match self.case {
            FindCase::Insensitive => (&theme.strings.find_any_case, ThemeToken::Muted),
            FindCase::Sensitive => (&theme.strings.find_match_case, ThemeToken::Foreground),
            FindCase::Smart => (&theme.strings.find_smart_case, ThemeToken::Accent),
        };
        self.case_button.show_tooltip(name);
        self.case_button.show_tone(Some(tone));
        self.case_button
            .set_active(self.case == FindCase::Sensitive);
    }
}

impl Widget for FindCard {
    type Output = ();
    type Response = FindCardResponse;

    /// A text beam over the query, an arrow over the rest of the card.
    fn cursor_at(&self, point: Point) -> Option<CursorIcon> {
        self.drawn?;
        self.field
            .cursor_at(point)
            .or_else(|| self.contains(point).then_some(CursorIcon::Default))
    }

    /// Reacts to `input` while the card is open, as the module
    /// documentation lists: keys only while a search is typed on it and it
    /// has the keyboard, and the presses that land on it. Asks for a redraw
    /// whenever it used the input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> FindCardResponse {
        let response = match input {
            _ if !self.is_open() => FindCardResponse::Ignored,
            Input::Ime(_) | Input::Key(_) if !self.focused => FindCardResponse::Ignored,
            Input::Key(key) => self.handle_key(*key, cx),
            Input::Ime(_) => match self.has_keyboard(Part::Query) {
                true => {
                    let edited = self.field.handle(input, cx);
                    self.edited(edited)
                }
                false => FindCardResponse::Ignored,
            },
            _ => self.handle_pointer(input, cx),
        };
        if !response.is_ignored() {
            cx.request_redraw();
        }
        response
    }

    /// Tells the card whether it has the keyboard, which it takes itself
    /// when it opens or its query is pressed: a card without it keeps its
    /// query, and draws no caret.
    fn set_focused(&mut self, focused: bool) {
        if self.focused != focused {
            self.focused = focused;
            self.pass_focus();
        }
    }

    /// Whether the card has the keyboard: a search is typed on it, and the
    /// app has not said it lost the focus.
    fn is_focused(&self) -> bool {
        self.focused && self.is_typing()
    }

    /// Asks for the redraws of the caret's blink and the button's fade,
    /// returning when the next is due.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        if !self.is_open() {
            return None;
        }
        let blink = self.field.about_to_wait(cx);
        let fade = match self.shows_case {
            true => self.case_button.about_to_wait(cx),
            false => None,
        };
        blink.into_iter().chain(fade).min()
    }

    /// Draws the card hung from the top right corner of `area`, the area
    /// being searched; nothing while it is closed.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        if !self.is_open() {
            return;
        }
        self.show_case(theme);
        let scale_factor = frame.scale_factor();
        let cx = MeasureCx::new(frame, theme);
        let (line, space) = (cx.label_line, cx.label_space);
        let gap = logical(EDGE_GAP, scale_factor);
        let pad = (PAD_SPACES * space).round();
        let part_gap = (GAP_SPACES * space).round();
        let inset = Popup::inset(&theme.shape, scale_factor);
        let room = (area.width - 2.0 * gap).max(MIN_WIDTH_SPACES * space);
        let unit = TextUnit {
            across: space,
            down: line,
        };
        let asked = self.width.unwrap_or(Extent::Text(WIDTH_SPACES));
        let asked = match asked.length(true, unit, scale_factor) {
            Length::Fixed(pixels) => pixels,
            Length::Percent(share) => share * area.width,
            Length::Auto | Length::Flex(_) => room,
        };
        let width = asked.min(room).max(MIN_WIDTH_SPACES * space).floor();
        let button_width = self.case_button.width(frame, theme).ceil();
        let button_height = self.case_button.measure(button_width, &cx);
        let field_height = self.field.measure(width, &cx);
        // As tall without the button, so the card holds still when it goes.
        let row = field_height.max(button_height);
        let height = (row + 2.0 * (pad + inset)).ceil();
        let anchor = Rect::new(area.x + area.width - gap - width, area.y + gap, width, 0.0);
        let popup = Popup::new(anchor, width, height, PopupSide::Below, frame.bounds());
        let open = popup.open(frame, theme);
        self.drawn = Some(popup.rect());
        let content = popup.content(&theme.shape, scale_factor);
        let middle = |height: f32| (content.y + pad + (row - height) / 2.0).round();
        let label = StyledText::from(
            Span::new(self.label.as_str(), TextColor::Token(ThemeToken::Muted)).bold(),
        );
        let label_x = content.x + pad;
        let field_x = match self.label.is_empty() {
            true => label_x,
            false => label_x + styled_label_width(frame, theme, &label).ceil() + part_gap,
        };
        let button_x = content.x + content.width - pad - button_width;
        let button = Rect::new(button_x, middle(button_height), button_width, button_height);
        let field_end = match self.shows_case {
            true => button_x - part_gap,
            false => button_x + button_width,
        };
        let field_width = (field_end - field_x).max(space);
        let field = Rect::new(field_x, middle(field_height), field_width, field_height);
        frame.overlay(|frame| {
            let at = Point::new(label_x, middle(line));
            draw_styled_label(frame, theme, &label, at, content);
            self.field.draw(frame, field, theme);
            if self.shows_case {
                self.case_button.draw(frame, button, theme);
            }
        });
        frame.close_box(open);
    }
}

impl Response for FindCardResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Which way through the history `key` goes, or `None` for another key.
fn recall_step(key: Key) -> Option<RecallStep> {
    match (key.code, key.mods) {
        (KeyCode::Up, Mods::NONE) | (KeyCode::Char('p'), Mods::ALT | Mods::CTRL) => {
            Some(RecallStep::Older)
        }
        (KeyCode::Down, Mods::NONE) | (KeyCode::Char('n'), Mods::ALT | Mods::CTRL) => {
            Some(RecallStep::Newer)
        }
        _ => None,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::access::find_node;
    use crate::app::offscreen;
    use crate::base::key::parse_key;
    use crate::input::event::{ButtonInput, ImeInput, PointerButton};
    use crate::testing::{TestWindow, access_tree, drawn_text, own_icons, ui_text};
    use crate::widgets::label_space;

    const FIND: FocusId = FocusId::new("find");

    /// An 800 by 600 window.
    fn window() -> TestWindow {
        TestWindow::new(800, 600)
    }

    /// `card` drawn over the whole of an 800 by 600 frame.
    fn draw(card: &mut FindCard) -> Frame {
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        card.draw(&mut frame, bounds, &Theme::dark());
        card.access(&mut frame, FIND);
        frame
    }

    /// An open card with `query` typed, as last drawn.
    fn typed(query: &str) -> FindCard {
        let mut card = FindCard::new("/");
        card.open();
        type_text(&mut card, query);
        draw(&mut card);
        card
    }

    fn type_text(card: &mut FindCard, text: &str) {
        for c in text.chars() {
            let key = Input::Key(Key::new(KeyCode::Char(c), Mods::NONE));
            assert_eq!(window().feed(card, &key), FindCardResponse::Changed);
        }
    }

    fn press_key(card: &mut FindCard, spec: &str) -> FindCardResponse {
        let key = parse_key(spec).expect("a key");
        window().feed(card, &Input::Key(key))
    }

    /// Submits `query` typed on a card just opened.
    fn search(card: &mut FindCard, query: &str) {
        card.open();
        type_text(card, query);
        assert_eq!(press_key(card, "RET"), FindCardResponse::Submitted);
    }

    fn left(pressed: bool, at: Point) -> Input {
        Input::PointerButton(match pressed {
            true => ButtonInput::press(PointerButton::Left, at),
            false => ButtonInput::release(PointerButton::Left, at),
        })
    }

    fn middle(rect: Rect) -> Point {
        Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    }

    /// Clicks the case button of `card`, as last drawn.
    fn click_case(card: &mut FindCard) -> FindCardResponse {
        let at = middle(card.case_button.drawn().expect("drawn"));
        let mut window = window();
        assert_eq!(
            window.feed(card, &left(true, at)),
            FindCardResponse::Handled
        );
        window.feed(card, &left(false, at))
    }

    #[test]
    fn test_the_card_hangs_from_the_area_s_top_right_corner() {
        let mut card = typed("needle");
        let frame = draw(&mut card);
        let rect = card.rect().expect("drawn");
        assert!(
            rect.x + rect.width <= 800.0 && rect.x + rect.width >= 780.0,
            "{rect:?}"
        );
        assert!(rect.y <= 20.0, "{rect:?}");
        assert_eq!(drawn_text(&frame), ["/", "needle"]);
        assert_eq!(own_icons(&frame), [Icon::CaseSensitive]);
        let button = card.case_button.drawn().expect("drawn");
        assert!(rect.contains(middle(button)), "{button:?} in {rect:?}");
    }

    #[test]
    fn test_the_card_is_as_wide_as_the_app_asks_down_to_its_least() {
        let width = |card: FindCard| {
            let mut card = card;
            card.open();
            draw(&mut card);
            card.rect().expect("drawn").width
        };
        let space = label_space(&offscreen::plain_frame(800, 600), &Theme::dark());
        let default = width(FindCard::new("/"));
        let wide = width(FindCard::new("/").with_width(Extent::Text(66.0)));
        assert!(wide > default + 20.0 * space, "{wide} past {default}");
        let tiny = width(FindCard::new("/").with_width(Extent::Hairline));
        assert!(tiny >= (MIN_WIDTH_SPACES * space).floor(), "{tiny}");
    }

    #[test]
    fn test_a_closed_card_shows_nothing_and_leaves_every_input_alone() {
        let mut card = FindCard::new("/");
        assert_eq!(drawn_text(&draw(&mut card)), [""; 0]);
        assert_eq!(press_key(&mut card, "a"), FindCardResponse::Ignored);
        card.open();
        draw(&mut card);
        let on = middle(card.rect().expect("drawn"));
        card.close();
        let press = left(true, on);
        assert_eq!(
            window().feed(&mut card, &press),
            FindCardResponse::Ignored,
            "where it was"
        );
        assert_eq!(card.cursor_at(on), None);
    }

    #[test]
    fn test_enter_rests_the_card_whose_keys_then_go_to_the_app() {
        let mut card = typed("needle");
        assert!(card.cursor_area().is_some(), "for the input method");
        assert_eq!(press_key(&mut card, "RET"), FindCardResponse::Submitted);
        assert!(card.is_open() && !card.is_typing() && !card.is_focused());
        for key in ["n", "ESC", "RET", "<up>"] {
            assert_eq!(
                press_key(&mut card, key),
                FindCardResponse::Ignored,
                "{key}"
            );
        }
        card.set_count(Some("3 of 12"));
        assert_eq!(drawn_text(&draw(&mut card)), ["/", "3 of 12", "needle"]);
        assert_eq!(card.cursor_area(), None, "no caret");
        let query = middle(card.field.cursor_area().expect("drawn"));
        let press = left(true, query);
        assert_eq!(window().feed(&mut card, &press), FindCardResponse::Resumed);
        assert!(card.is_typing(), "a press on the query types on");
    }

    #[test]
    fn test_escape_closes_the_card_and_keeps_its_query_out_of_the_history() {
        let mut card = typed("needle");
        assert_eq!(press_key(&mut card, "ESC"), FindCardResponse::Cancelled);
        assert!(!card.is_open());
        assert_eq!(card.history(), [""; 0]);
        card.open();
        assert_eq!(card.query(), "", "a new search starts empty");
        type_text(&mut card, "a");
        card.close();
        card.show("?", "b");
        card.submit();
        assert_eq!(card.history(), [""; 0], "nor one closed or only shown");
    }

    #[test]
    fn test_a_press_outside_reaches_what_is_under_and_submit_keeps_the_query() {
        let mut card = typed("needle");
        let outside = left(true, Point::new(5.0, 500.0));
        assert_eq!(
            window().feed(&mut card, &outside),
            FindCardResponse::Ignored
        );
        assert!(card.is_typing(), "what it means is the app's to say");
        card.set_focused(false);
        assert_eq!(press_key(&mut card, "x"), FindCardResponse::Ignored);
        card.submit();
        assert_eq!(card.history(), ["needle"]);
        assert!(card.is_open() && !card.is_typing());
        let rect = card.rect().expect("drawn");
        let edge = left(true, Point::new(rect.x + 2.0, rect.y + 2.0));
        assert_eq!(window().feed(&mut card, &edge), FindCardResponse::Handled);
    }

    #[test]
    fn test_the_history_is_walked_both_ways_back_to_what_was_typed() {
        let mut card = FindCard::new("/");
        for query in ["one", "two", "one", ""] {
            search(&mut card, query);
        }
        assert_eq!(card.history(), ["one", "two"], "each once, latest first");
        card.open();
        type_text(&mut card, "thr");
        let mut step = |key: &str| {
            let response = press_key(&mut card, key);
            (response, card.query().to_owned())
        };
        let changed = |query: &str| (FindCardResponse::Changed, query.to_owned());
        assert_eq!(step("<up>"), changed("one"));
        assert_eq!(step("C-p"), changed("two"));
        let oldest = (FindCardResponse::Handled, "two".to_owned());
        assert_eq!(step("M-p"), oldest, "none older");
        assert_eq!(step("C-n"), changed("one"));
        assert_eq!(step("<down>"), changed("thr"));
        let own = (FindCardResponse::Handled, "thr".to_owned());
        assert_eq!(step("M-n"), own, "none newer");
        step("<up>");
        assert_eq!(step("s"), changed("ones"));
        assert_eq!(step("<down>").1, "ones", "edited, it is the user's own");
    }

    #[test]
    fn test_the_history_recalled_passes_over_the_query_shown() {
        let mut card = FindCard::new("/");
        card.set_history(["one", "two"]);
        card.open_with("one");
        assert_eq!(press_key(&mut card, "<up>"), FindCardResponse::Changed);
        assert_eq!(card.query(), "two");
    }

    #[test]
    fn test_the_button_and_the_command_cycle_the_case_which_outlasts_the_card() {
        let mut card = typed("a");
        let cases = [
            FindCase::Sensitive,
            FindCase::Insensitive,
            FindCase::Smart,
            FindCase::Sensitive,
        ];
        for case in cases {
            assert_eq!(click_case(&mut card), FindCardResponse::CaseChanged(case));
            draw(&mut card);
        }
        assert!(card.is_typing(), "the keyboard stays with the query");
        card.close();
        assert_eq!(card.cycle_case(), FindCase::Insensitive);
        card.open();
        assert_eq!(card.case(), FindCase::Insensitive);
        let heard = ui_text(&draw(&mut card), "t");
        assert!(heard.contains("Any case"), "{heard}");
    }

    #[test]
    fn test_tab_reaches_the_case_button_and_shift_tab_the_query() {
        let mut card = typed("a");
        assert_eq!(press_key(&mut card, "TAB"), FindCardResponse::Handled);
        assert_eq!(card.cursor_area(), None, "no caret in the query");
        let sensitive = FindCardResponse::CaseChanged(FindCase::Sensitive);
        assert_eq!(press_key(&mut card, "RET"), sensitive);
        assert_eq!(
            press_key(&mut card, "TAB"),
            FindCardResponse::Ignored,
            "on to the app's next stop"
        );
        assert_eq!(press_key(&mut card, "S-TAB"), FindCardResponse::Handled);
        type_text(&mut card, "b");
        assert_eq!(card.query(), "ab");
    }

    #[test]
    fn test_without_its_case_button_nothing_reaches_it_and_the_query_has_its_room() {
        let mut card = typed("a");
        let at = middle(card.case_button.drawn().expect("drawn"));
        press_key(&mut card, "TAB");
        card.set_case_button(false);
        type_text(&mut card, "b");
        assert_eq!(card.query(), "ab", "the keyboard went to the query");
        let frame = draw(&mut card);
        assert!(own_icons(&frame).is_empty());
        assert!(!ui_text(&frame, "t").contains("Smart case"));
        assert_eq!(press_key(&mut card, "TAB"), FindCardResponse::Ignored);
        let click = AccessAction::Click(FIND.child(CASE_NODE));
        card.access_action(FIND, click);
        window().feed(&mut card, &left(true, at));
        window().feed(&mut card, &left(false, at));
        assert_eq!(card.cursor_at(at), Some(CursorIcon::Text));
        assert_eq!((card.cycle_case(), card.case()), Default::default());
        card.set_case_button(true);
        assert_eq!(own_icons(&draw(&mut card)).len(), 1);
        assert_eq!(card.cycle_case(), FindCase::Sensitive);
    }

    #[test]
    fn test_opening_with_a_query_selects_it_and_composed_text_replaces_it() {
        let mut card = FindCard::new("/");
        card.open_with("old");
        let composed = Input::Ime(ImeInput::Commit("日本".into()));
        assert_eq!(
            window().feed(&mut card, &composed),
            FindCardResponse::Changed
        );
        assert_eq!(card.query(), "日本");
    }

    #[test]
    fn test_showing_another_search_rests_the_card_on_it() {
        let mut card = typed("one");
        card.show("?", "two");
        assert!(!card.is_typing());
        assert_eq!(drawn_text(&draw(&mut card)), ["?", "two"]);
        assert_eq!(card.history(), [""; 0]);
    }

    #[test]
    fn test_screen_readers_hear_a_search_box_and_type_in_it() {
        let mut card = typed("needle");
        card.set_count(Some("3 of 12"));
        let update = access_tree(&draw(&mut card), "t");
        let query = find_node(&update, FIND).expect("described");
        assert_eq!(query.role(), Role::SearchInput);
        assert_eq!((query.label(), query.value()), (Some("/"), Some("needle")));
        assert_eq!(query.description(), Some("3 of 12"));
        let button = find_node(&update, FIND.child(CASE_NODE)).expect("described");
        assert_eq!(
            (button.label(), button.toggled()),
            (Some("Smart case"), None)
        );
        let case = AccessAction::Click(FIND.child(CASE_NODE));
        assert_eq!(
            card.access_action(FIND, case),
            FindCardResponse::CaseChanged(FindCase::Sensitive)
        );
        let other = AccessAction::Click(FocusId::new("other"));
        assert_eq!(card.access_action(FIND, other), FindCardResponse::Ignored);
    }
}
