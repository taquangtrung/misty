//! One picker session: the query, the source, the matcher, the rows on
//! screen, and the selection, the action menu, the preview, saving, and
//! resuming over them.
//!
//! The session never waits: rows stream in from the source, matches come
//! back from the matcher, and both are taken in by `tick`. The selection
//! stays on its row as rows arrive, and on the best match until it is moved.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use super::super::super::app::access::AccessAction;
use super::super::super::app::context::EventCx;
use super::super::super::app::focus::FocusId;
use super::super::super::app::widget::Widget;
use super::super::super::base::key::{Key, KeyCode, Mods};
use super::super::super::base::list::scroll_to_show;
use super::super::super::base::strings::Strings;
use super::super::super::base::theme::LabelFont;
use super::super::super::input::event::ImeInput;
use super::super::super::platform::waker::Waker;
use super::super::text_field::{TextField, TextFieldResponse};
use super::act::PickerAct;
use super::history::Recency;
use super::matcher::{MatchReply, Matcher, Shown, Tracked};
use super::query::Query;
use super::row::{Highlights, Row, RowKey};
use super::source::{
    Action, ActionId, Batch, Feed, Matching, PreviewKind, Resume, Source, SourceKey,
};

// ========================================================================
// Constants
// ========================================================================

/// What the count ends with while rows are still coming.
const WORKING_MARK: &str = " …";

/// How long the typing pauses before a source that matches by itself is
/// fed the query.
const QUERY_PAUSE: Duration = Duration::from_millis(150);

/// How long the selection rests before its row is previewed.
const PREVIEW_PAUSE: Duration = Duration::from_millis(50);

/// How many lines of rows a picker asks for before its view says how many
/// it shows: more than any screen holds, so no picker opens short.
const OPENING_LINES: usize = 100;

/// How many pages of rows are held above and below those on screen, so a
/// move or a page key scrolls without waiting on the matcher.
const MARGIN_PAGES: usize = 2;

/// How often [`PickerSession::settle`] looks for the first rows, and an accept
/// for the matcher's answer to the query just typed.
const SETTLE_POLL: Duration = Duration::from_micros(200);

/// The longest an accept waits for the matcher to answer the query typed
/// since the last tick, so Enter right after typing runs the best match of
/// the query typed, not of the one before it.
const ACCEPT_PATIENCE: Duration = Duration::from_millis(250);

/// What stands between a saved row's label and its description.
const SAVED_DESCRIPTION_GAP: &str = "  ";

// ========================================================================
// Data Structures
// ========================================================================

/// One picker session over a source of rows doing `O`s and previewing as
/// `P`s, both the app's own types.
pub struct PickerSession<O, P = ()> {
    /// The rows the matcher last sent: those on screen, and a margin of
    /// pages above and below them that a move scrolls through at once.
    shown: Vec<Shown>,
    /// Whether Enter was pressed before the rows of the query typed came,
    /// to run once they do; typing or moving the selection drops it.
    accept_held: bool,
    /// The generation of a query the matcher has not answered yet, while
    /// the rows held are still those of the query before it.
    awaited: Option<u64>,
    /// The batches of a stream being fed, while it is.
    feed: Option<Receiver<Batch>>,
    /// The index among the matches of the first row on screen.
    first: usize,
    /// The index among the matches of the first row held in `shown`.
    held: usize,
    /// When the query is next fed to a source that matches by itself.
    due: Option<Instant>,
    /// Why the source stopped, when it failed.
    error: Option<String>,
    /// The query as typed.
    field: TextField,
    /// This picker's earlier queries, newest first, and which is recalled.
    history: Vec<String>,
    history_at: Option<usize>,
    /// The query being typed when the history was first stepped into.
    live_query: String,
    /// How many lines of rows the list shows.
    lines: usize,
    /// None for a picker whose query is the answer.
    matcher: Option<Matcher>,
    /// How many rows match, and how many there are in all.
    matched: usize,
    total: usize,
    /// The action menu, while it is open.
    menu: Option<ActionMenu>,
    /// Whether the selection was moved, so it stays on its row; else it
    /// stays on the best match.
    moved: bool,
    /// Whether the side panel is shown.
    panel: bool,
    /// Whether the user placed the view, moving the selection, so rows
    /// coming in never move it; one the picker placed (on its best match,
    /// on a row preselected) scrolls back to fill its room.
    placed: bool,
    /// When the selected row is previewed, and the row last previewed.
    preview_due: Option<Instant>,
    previewed: Option<RowKey>,
    /// The rows' use, for a source ranking recently used first.
    recency: Recency,
    /// Whether the matched rows were asked for, to save them.
    saving: bool,
    /// Match indices where each section begins; empty when unsectioned.
    section_starts: Vec<usize>,
    /// The index among the matches of the selected row.
    selected: usize,
    /// The selected row's key, once it has been on screen.
    selected_key: Option<RowKey>,
    /// Where the rows come from.
    source: Box<dyn Source<O, P>>,
    /// Where the rows stand.
    status: Status,
}

/// A closed picker session kept to resume, its work stopped.
pub struct Parked<O, P = ()>(Box<PickerSession<O, P>>);

/// What a picker remembers from its earlier sessions, for the app to keep
/// with its own state and hand back when it opens the picker again.
#[derive(Clone, Debug, Default)]
pub struct PickerMemory {
    /// The picker's earlier queries, newest first (see
    /// [`History::of`](super::history::History::of)).
    pub history: Vec<String>,
    /// Whether its side panel was shown.
    pub panel: bool,
    /// How its rows were used, for a source ranking recently used first.
    pub recency: Recency,
}

/// The action menu over a picker: the selected row's actions, filtered.
struct ActionMenu {
    /// The selected row's actions, in order.
    actions: Vec<Action>,
    /// What is typed to filter them.
    filter: TextField,
    /// The row the menu was opened over.
    row: RowKey,
    /// The index among the actions kept of the one selected.
    selected: usize,
}

/// Where a picker session's rows stand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Status {
    /// The source stopped at its cap with rows left.
    Capped,
    /// Every row is in and matched.
    Done,
    /// Rows are still coming, or being matched.
    Working,
}

/// What an act or a key did.
#[derive(Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Reply<O> {
    /// Close the picker.
    Close,
    /// The picker took it.
    Consumed,
    /// The picker has no use for it.
    Ignored,
    /// Saving was asked for with no rows matching; the app says so.
    NothingToSave,
    /// Carry this out and close the picker.
    Run(O),
}

/// What a tick took in.
#[derive(Debug)]
pub struct Tick<O, P = ()> {
    /// When to tick again for work waiting on a pause.
    pub again: Option<Instant>,
    /// What saving the rows came to, where the source saves them its own
    /// way, or what an `Enter` held for the query's rows ran once they
    /// came: carry it out and close the picker.
    pub outcome: Option<O>,
    /// The rows saved as lines of text, where the source saves them no way
    /// of its own: keep them as the app keeps text, and close the picker.
    pub saved: Option<SavedLines>,
    /// What to preview, when the selection came to rest on another row.
    pub preview: Option<PreviewUpdate<P>>,
    /// Whether the view changed.
    pub redraw: bool,
}

/// A picker's rows saved as lines of text, for the app to keep.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SavedLines {
    /// Each row as it read: its label, and its description after it.
    pub lines: Vec<String>,
    /// What the picker is called (see `Source::name`).
    pub name: String,
    /// What the rows were filtered by; empty for every row.
    pub query: String,
}

/// A change to what the preview shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PreviewUpdate<P> {
    /// Show nothing: the row has nothing to preview, or the panel is hidden.
    Clear,
    /// Show this.
    Show(P),
}

/// What a picker session shows, for its view to draw: [`Picker`]
/// draws it, and an app with a picker view of its own reads it from
/// [`PickerSession::view`]. Fields are added over time, so it is only read,
/// never built.
///
/// [`Picker`]: crate::widgets::Picker
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SessionView {
    /// Why the source stopped, when it failed.
    pub error: Option<String>,
    /// What the picker offers now, for a line naming their keys.
    pub hints: Vec<PickerAct>,
    /// Whether the source's rows lead with icons, whatever the rows shown.
    pub icons: bool,
    /// How many rows match, and how many there are.
    pub matched: usize,
    /// The action menu, while it is open.
    pub menu: Option<MenuView>,
    /// Whether the side panel is shown.
    pub panel: bool,
    /// What the query line says, dimmed, while nothing is typed.
    pub placeholder: String,
    /// Where the selected row stands among the matches, from zero; `None`
    /// with nothing matching.
    pub position: Option<usize>,
    /// The kind of preview the picker has.
    pub preview_kind: PreviewKind,
    /// The query as typed.
    pub query: String,
    /// The rows on screen.
    pub rows: Vec<ViewRow>,
    /// The index in `rows` of the selected row, when it is on screen.
    pub selected: Option<usize>,
    /// Where the rows stand.
    pub status: Status,
    /// What the picker is headed by.
    pub title: String,
    /// How many rows there are in all.
    pub total: usize,
}

/// One row as drawn.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ViewRow {
    /// The row's actions shown as buttons.
    pub buttons: Vec<Action>,
    /// The letters lit in each field.
    pub lit: Highlights,
    /// The row drawn, as its source gave it.
    pub row: Row,
}

/// The action menu as drawn.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MenuView {
    /// The actions the filter keeps.
    pub actions: Vec<Action>,
    /// What is typed to filter them.
    pub filter: String,
    /// The index of the selected action.
    pub selected: usize,
}

// ========================================================================
// PickerSession Implementations
// ========================================================================

impl<O, P> PickerSession<O, P> {
    // --------------------------------------------------------------------
    // Opening
    // --------------------------------------------------------------------

    /// Open over `source`, with what its picker remembers, matching on a
    /// worker thread that wakes the event loop through `waker` when it has
    /// rows.
    pub fn open<M: Send + 'static>(
        source: Box<dyn Source<O, P>>,
        memory: PickerMemory,
        waker: Waker<M>,
    ) -> Self {
        Self::waking(source, memory, move || waker.wake())
    }

    /// Open over `source` as [`PickerSession::open`] does, the matcher's worker
    /// calling `wake` when it has rows: for an app that wakes its event
    /// loop through its own closure.
    pub fn waking(
        source: Box<dyn Source<O, P>>,
        memory: PickerMemory,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        Self::with_wake(source, memory, Some(Box::new(wake)))
    }

    /// Open over `source` as [`PickerSession::open`] does, but matching on the
    /// calling thread, each call done before it returns: for tests, which
    /// must never wait on a thread.
    pub fn synchronous(source: Box<dyn Source<O, P>>, memory: PickerMemory) -> Self {
        Self::with_wake(source, memory, None)
    }

    /// Open over `source`, matching on a worker that calls `wake`, or on the
    /// calling thread without one.
    fn with_wake(
        source: Box<dyn Source<O, P>>,
        memory: PickerMemory,
        wake: Option<Box<dyn Fn() + Send>>,
    ) -> Self {
        let mut picker = Self {
            accept_held: false,
            awaited: None,
            due: None,
            error: None,
            feed: None,
            field: focused_field(),
            first: 0,
            history: memory.history,
            held: 0,
            history_at: None,
            lines: OPENING_LINES,
            live_query: String::new(),
            matched: 0,
            matcher: new_matcher(source.matching(), wake),
            menu: None,
            moved: false,
            placed: false,
            panel: memory.panel,
            preview_due: None,
            previewed: None,
            recency: memory.recency,
            saving: false,
            section_starts: Vec::new(),
            selected: 0,
            selected_key: None,
            shown: Vec::new(),
            source,
            status: Status::Working,
            total: 0,
        };
        picker.start_feed();
        picker.request_rows();
        picker
    }

    /// The picker's name, what the app keeps its memory under.
    pub fn id(&self) -> &'static str {
        self.source.id()
    }

    /// The font the source sets its rows in, or `None` for the theme's
    /// label font.
    pub fn row_font(&self) -> Option<LabelFont> {
        self.source.row_font()
    }

    /// The query field, for the picker's view to draw.
    pub(crate) fn field(&self) -> &TextField {
        &self.field
    }

    /// The query field, for the picker's view to draw and hand the pointer.
    pub(crate) fn field_mut(&mut self) -> &mut TextField {
        &mut self.field
    }

    /// The query as typed.
    pub fn query(&self) -> &str {
        self.field.text()
    }

    /// The kind of preview the picker has: where the app shows it.
    pub fn preview_kind(&self) -> PreviewKind {
        self.source.preview_kind()
    }

    /// Whether the side panel is shown, to remember for the next opening.
    pub fn is_panel_shown(&self) -> bool {
        self.panel
    }

    /// The name a chosen row's use is remembered by.
    pub fn recency_name(&self, row: RowKey) -> Option<String> {
        self.source
            .ranks_recent()
            .then(|| self.source.recency_name(row))
            .flatten()
    }

    /// The selected row's key, when there is one.
    pub fn selected_row(&self) -> Option<RowKey> {
        self.selected_key
    }

    /// The selected row's actions, as its action menu lists them: none when
    /// no row is selected.
    pub fn selected_actions(&self) -> Vec<Action> {
        self.selected_key
            .map(|row| self.source.actions(row))
            .unwrap_or_default()
    }

    // --------------------------------------------------------------------
    // Keys
    // --------------------------------------------------------------------

    /// Do `act`, given how many lines of rows the list shows.
    pub fn act(&mut self, act: PickerAct, lines: usize, now: Instant) -> Reply<O> {
        self.lines = lines.max(1);
        if self.menu.is_some() {
            return self.act_in_menu(act);
        }
        match act {
            PickerAct::Accept => self.accept(),
            PickerAct::ActionMenu => self.open_menu(),
            PickerAct::Close => Reply::Close,
            PickerAct::HistoryNext => self.step_history(false, now),
            PickerAct::HistoryPrevious => self.step_history(true, now),
            PickerAct::Next => self.move_selection(1),
            PickerAct::NextSection => self.move_section(true),
            PickerAct::PageDown => self.move_selection(self.fit() as isize),
            PickerAct::PageUp => self.move_selection(-(self.fit() as isize)),
            PickerAct::Previous => self.move_selection(-1),
            PickerAct::PreviousSection => self.move_section(false),
            PickerAct::Save => self.save(),
            PickerAct::TogglePanel => self.toggle_panel(now),
        }
    }

    /// Say how many lines of rows the list shows, as its view last drew it.
    pub fn set_lines(&mut self, lines: usize) {
        let lines = lines.max(1);
        if lines != self.lines {
            self.lines = lines;
            self.fill_room();
            self.request_rows();
        }
    }

    /// A key the app binds to no act: the source's own, else the query's,
    /// which takes the editing keys of a [`TextField`], copying to and
    /// pasting from the context's clipboard.
    pub fn key(&mut self, key: Key, cx: &mut EventCx<'_>, now: Instant) -> Reply<O> {
        if let Some(menu) = &mut self.menu {
            return match menu.filter.handle_key(key, cx) {
                TextFieldResponse::Changed => {
                    menu.selected = 0;
                    Reply::Consumed
                }
                TextFieldResponse::Handled => Reply::Consumed,
                TextFieldResponse::Ignored => Reply::Ignored,
            };
        }
        if let Some(reply) = self.source_key(&key) {
            return reply;
        }
        let response = self.field.handle_key(key, cx);
        self.follow_query(response, now)
    }

    /// Text an input method composes or commits, typed into the query, or
    /// into the action menu's filter while it is open.
    pub fn ime(&mut self, ime: &ImeInput, now: Instant) -> Reply<O> {
        if let Some(menu) = &mut self.menu {
            menu.selected = 0;
            return match menu.filter.handle_ime(ime) {
                TextFieldResponse::Changed | TextFieldResponse::Handled => Reply::Consumed,
                TextFieldResponse::Ignored => Reply::Ignored,
            };
        }
        let response = self.field.handle_ime(ime);
        self.follow_query(response, now)
    }

    /// Does what a screen reader's `action` asks of the query's field,
    /// described as `id`.
    pub(crate) fn access_query(
        &mut self,
        id: FocusId,
        action: AccessAction,
        now: Instant,
    ) -> Reply<O> {
        let response = self.field.access_action(id, action);
        self.follow_query(response, now)
    }

    /// Types `text` into the query at its caret, over a seed still
    /// selected: text the app pastes itself, as a terminal's paste.
    pub fn paste(&mut self, text: &str, now: Instant) {
        let response = self.field.insert(text);
        self.follow_query(response, now);
    }

    /// Start the query as `text`, the word under the cursor, selected, so
    /// the first character typed or a deletion replaces it whole and a move
    /// keeps it to edit. A query already there, a resumed session's, is
    /// kept.
    pub fn seed(&mut self, text: &str, now: Instant) {
        if text.is_empty() || !self.query().is_empty() {
            return;
        }
        self.field.set_text(text);
        self.field.select_all();
        self.query_changed(now);
    }

    /// Run a source action bound to a key on the selected row, with no menu.
    pub fn run_action(&mut self, action: ActionId) -> Reply<O> {
        let Some(row) = self.selected_key else {
            return Reply::Ignored;
        };
        self.run(action, row)
    }

    /// A click on a button of the row `at` on screen.
    pub fn click_button(&mut self, at: usize, action: ActionId) -> Reply<O> {
        let Some(shown) = self.on_screen().get(at) else {
            return Reply::Ignored;
        };
        let row = shown.row.key;
        self.run(action, row)
    }

    /// Start selected on `row` rather than the best match: a live picker on
    /// the line its view's cursor is on.
    pub fn preselect(&mut self, row: RowKey) {
        self.moved = true;
        self.selected_key = Some(row);
        self.request_rows();
    }

    /// Select the row `at` on screen, as a click does: the action menu's
    /// while it is open over the list.
    pub fn select_shown(&mut self, at: usize) {
        if let Some(menu) = &mut self.menu {
            if at < menu.kept().len() {
                menu.selected = at;
            }
            return;
        }
        if at < self.on_screen().len() {
            self.select(self.first + at);
        }
    }

    // --------------------------------------------------------------------
    // Ticking
    // --------------------------------------------------------------------

    /// Take in what the source and the matcher sent, and do what a pause
    /// was waited for.
    pub fn tick(&mut self, now: Instant) -> Tick<O, P> {
        let mut redraw = false;
        if self.due.is_some_and(|due| due <= now) {
            self.due = None;
            self.refeed(true);
            redraw = true;
        }
        redraw |= self.take_batches();
        let (came, fresh) = self.take_fresh_matches();
        redraw |= came;
        let (mut outcome, saved) = match self.take_saved() {
            Some(Ok(outcome)) => (Some(outcome), None),
            Some(Err(lines)) => (None, Some(lines)),
            None => (None, None),
        };
        if self.accept_held && fresh && self.awaited.is_none() {
            self.accept_held = false;
            if let Reply::Run(ran) = self.accept_now() {
                outcome = outcome.or(Some(ran));
            }
        }
        let preview = self.take_preview(now);
        Tick {
            again: [self.due, self.preview_due].into_iter().flatten().min(),
            outcome,
            preview,
            redraw,
            saved,
        }
    }

    /// Wait up to `patience` for the first rows, so a picker whose rows come
    /// at once is first drawn with them rather than empty. Says whether they
    /// came, or the source had none, in time.
    pub fn settle(&mut self, patience: Duration) -> bool {
        let deadline = Instant::now() + patience;
        loop {
            self.take_batches();
            let Some(matcher) = &mut self.matcher else {
                return true;
            };
            if let Some(reply) = matcher.poll() {
                // Idle with no more rows to come: the source had none.
                let idle = !reply.working && self.feed.is_none();
                self.apply(reply);
                if !self.shown.is_empty() || idle {
                    return true;
                }
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(SETTLE_POLL);
        }
    }

    /// What to draw.
    pub fn view(&self) -> SessionView {
        let query = self.query().to_string();
        let by_source = matches!(self.source.matching(), Matching::BySource(_));
        let on_screen = self.on_screen();
        let rows = on_screen
            .iter()
            .map(|shown| ViewRow {
                buttons: self
                    .source
                    .actions(shown.row.key)
                    .into_iter()
                    .filter(|action| action.button.is_some())
                    .collect(),
                // A source matching by itself lights its own matches; one
                // matched by words may light more of its own (the Todo
                // picker's keyword) beside the words typed.
                lit: match by_source {
                    true => self.source.highlights(&shown.row, &query),
                    false => merged(&shown.lit, self.source.highlights(&shown.row, &query)),
                },
                row: shown.row.clone(),
            })
            .collect();
        SessionView {
            error: self.error.clone(),
            hints: self.hints(),
            icons: self.source.shows_icons(),
            matched: self.matched,
            menu: self.menu.as_ref().map(ActionMenu::view),
            panel: self.panel,
            placeholder: self.source.placeholder(),
            position: (self.matched > 0).then_some(self.selected),
            preview_kind: self.source.preview_kind(),
            query,
            rows,
            selected: self
                .selected
                .checked_sub(self.first)
                .filter(|at| *at < on_screen.len()),
            status: self.status,
            title: self.source.title(),
            total: self.total,
        }
    }

    // --------------------------------------------------------------------
    // Resuming
    // --------------------------------------------------------------------

    /// Stop the work and keep the session to resume; `None` for a session
    /// that answered a question.
    pub fn park(mut self) -> Option<Parked<O, P>> {
        if self.source.resume() == Resume::Never {
            return None;
        }
        self.feed = None;
        self.due = None;
        self.menu = None;
        self.preview_due = None;
        self.previewed = None;
        self.saving = false;
        Some(Parked(Box::new(self)))
    }

    // --------------------------------------------------------------------
    // Internals
    // --------------------------------------------------------------------

    /// The query changed in `response`: match it, or wait for the pause to
    /// feed it.
    fn follow_query(&mut self, response: TextFieldResponse, now: Instant) -> Reply<O> {
        match response {
            TextFieldResponse::Changed => {
                self.history_at = None;
                self.query_changed(now);
                Reply::Consumed
            }
            TextFieldResponse::Handled => Reply::Consumed,
            TextFieldResponse::Ignored => Reply::Ignored,
        }
    }

    /// Feed the source from the start, for the query as it is.
    fn start_feed(&mut self) {
        if self.matcher.is_none() {
            self.status = Status::Done;
            return;
        }
        let query = self.query().to_string();
        self.status = Status::Working;
        self.error = None;
        match self.source.feed(&query) {
            Feed::Failed(reason) => {
                self.error = Some(reason);
                self.status = Status::Done;
            }
            Feed::Fixed(rows) => {
                self.push(rows);
                self.status = Status::Done;
            }
            Feed::Stream(batches) => self.feed = Some(batches),
        }
        self.pin_query_row();
    }

    /// Feed the source again: from no rows when `clear`, else after those
    /// held, which the matcher keeps once.
    fn refeed(&mut self, clear: bool) {
        if clear {
            if let Some(matcher) = &mut self.matcher {
                matcher.clear();
            }
            self.first = 0;
            self.held = 0;
            self.selected = 0;
        }
        self.feed = None;
        self.start_feed();
        self.request_rows();
    }

    /// Hand `rows` to the matcher, with their ranks by use when the source
    /// ranks by it; otherwise as they are, with no work per row here.
    fn push(&mut self, rows: Vec<Row>) {
        let Some(matcher) = &mut self.matcher else {
            return;
        };
        if !self.source.ranks_recent() {
            matcher.push(rows);
            return;
        }
        let id = self.source.id();
        let ranks = rows
            .iter()
            .map(|row| {
                self.source
                    .recency_name(row.key)
                    .map(|name| self.recency.rank(id, &name))
                    .unwrap_or_default()
            })
            .collect();
        matcher.push_ranked(rows, ranks);
    }

    /// Take in the batches the source sent; whether any came.
    fn take_batches(&mut self) -> bool {
        let Some(feed) = self.feed.take() else {
            return false;
        };
        let mut came = false;
        loop {
            match feed.try_recv() {
                Ok(batch) => {
                    came = true;
                    self.push(batch.rows);
                    self.pin_query_row();
                    if let Some(row) = batch.select.filter(|_| !self.moved) {
                        self.preselect(row);
                    }
                    if batch.error.is_some() {
                        self.error = batch.error;
                    }
                    if batch.done || batch.capped {
                        self.status = match batch.capped {
                            true => Status::Capped,
                            false => Status::Done,
                        };
                        self.request_rows();
                        return true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.status = Status::Done;
                    self.request_rows();
                    return true;
                }
            }
        }
        self.feed = Some(feed);
        if came {
            self.request_rows();
        }
        came
    }

    fn apply(&mut self, reply: MatchReply) {
        if self
            .awaited
            .is_some_and(|generation| reply.generation >= generation)
        {
            self.awaited = None;
        }
        self.matched = reply.matched;
        self.total = reply.total;
        if reply.working && self.status == Status::Done {
            self.status = Status::Working;
        }
        if !reply.working && self.status == Status::Working && self.feed.is_none() {
            self.status = Status::Done;
        }
        // Where the selection sits on screen, kept as the rows move under it.
        let on_screen = self.selected.saturating_sub(self.first);
        match reply.tracked.filter(|_| self.moved) {
            // A reply to a move made before the latest says where the
            // selection was; the latest one's reply places it.
            Some(_) if !reply.current => {}
            Some(at) => {
                self.selected = at;
                self.first = at.saturating_sub(on_screen);
            }
            None if !self.moved => {
                self.selected = 0;
                self.first = 0;
            }
            None => {}
        }
        self.held = reply.first;
        self.section_starts = reply.section_starts;
        self.shown = reply.rows;
        self.selected = self.selected.min(self.matched.saturating_sub(1));
        self.first = self.first.min(self.selected);
        // Back no further than the rows held, which the view draws from;
        // in a view the picker placed, those above them that would fill the
        // room are asked for, to scroll back to once they come. Rows coming
        // in above a view the user placed never move it.
        let first = self.first;
        self.fill_room();
        let wanted = self.first;
        self.first = self.first.max(self.held.min(first));
        self.selected_key = self.held_row(self.selected).map(|shown| shown.row.key);
        if !self.placed && wanted < self.first {
            self.first = wanted;
            self.request_rows();
            self.first = self.first.max(self.held.min(first));
        }
    }

    /// The rows asked to be saved, once the matcher handed them over: as
    /// the source's own outcome where it has one, else as lines of text.
    fn take_saved(&mut self) -> Option<Result<O, SavedLines>> {
        if !self.saving {
            return None;
        }
        let rows = self.matcher.as_mut()?.take_matched()?;
        self.saving = false;
        let query = self.field.text();
        let keys: Vec<RowKey> = rows.iter().map(|row| row.key).collect();
        Some(self.source.export(&keys, query).ok_or_else(|| SavedLines {
            lines: rows.iter().map(saved_line).collect(),
            name: self.source.name(),
            query: query.trim().to_string(),
        }))
    }

    fn take_preview(&mut self, now: Instant) -> Option<PreviewUpdate<P>> {
        let kind = self.source.preview_kind();
        let wanted = match kind {
            PreviewKind::Live => true,
            PreviewKind::None => false,
            PreviewKind::Panel => self.panel,
        };
        if !wanted || self.selected_key == self.previewed {
            self.preview_due = None;
            return None;
        }
        let due = *self.preview_due.get_or_insert(now + PREVIEW_PAUSE);
        if due > now {
            return None;
        }
        self.preview_due = None;
        self.previewed = self.selected_key;
        Some(
            match self.selected_key.and_then(|row| self.source.preview(row)) {
                Some(preview) => PreviewUpdate::Show(preview),
                None => PreviewUpdate::Clear,
            },
        )
    }

    /// The query changed: match it, or wait for the pause to feed it.
    fn query_changed(&mut self, now: Instant) {
        self.moved = false;
        self.placed = false;
        self.accept_held = false;
        let query = self.query().to_string();
        self.pin_query_row();
        match self.source.matching() {
            Matching::Answer => {}
            Matching::BySource(_) => self.due = Some(now + QUERY_PAUSE),
            Matching::Words(_) => {
                if let Some(matcher) = &mut self.matcher {
                    self.awaited = Some(matcher.set_query(&query));
                }
                self.first = 0;
                self.selected = 0;
                self.request_rows();
            }
        }
    }

    /// Pin the row the query stands for after the matches, as the source
    /// makes it of the query and the rows it has now.
    fn pin_query_row(&mut self) {
        let row = self.source.query_row(self.query());
        if let Some(matcher) = &mut self.matcher {
            matcher.pin(row);
        }
    }

    /// Ask the matcher for the rows on screen and the margin around them,
    /// tracking the selected row.
    fn request_rows(&mut self) {
        let fit = self.fit();
        let margin = fit * MARGIN_PAGES;
        let start = self.first.saturating_sub(margin);
        let tracked = self.selected_key.filter(|_| self.moved).map(|key| Tracked {
            key,
            offset: self.selected.saturating_sub(start),
        });
        if let Some(matcher) = &mut self.matcher {
            matcher.track(tracked);
            matcher.request_slice(start, (self.first - start) + fit + 1 + margin);
        }
    }

    /// The rows on screen, from those held.
    fn on_screen(&self) -> &[Shown] {
        let Some(start) = self.first.checked_sub(self.held) else {
            return &[];
        };
        let start = start.min(self.shown.len());
        let end = (start + self.fit() + 1).min(self.shown.len());
        &self.shown[start..end]
    }

    /// The row at `at` among the matches, when it is held.
    fn held_row(&self, at: usize) -> Option<&Shown> {
        self.shown.get(at.checked_sub(self.held)?)
    }

    /// How many rows fit: the list's lines, over the lines each row takes.
    /// Scroll back as far as the room below the last row allows, so the
    /// list never shows empty room under its last row while rows above
    /// its first are out of sight: as when it opened on its last row
    /// before it knew how many lines it shows. The selection stays in view.
    fn fill_room(&mut self) {
        self.first = self.first.min(self.matched.saturating_sub(self.fit()));
    }

    fn fit(&self) -> usize {
        let row_lines = self
            .shown
            .first()
            .map(|shown| shown.row.lines())
            .unwrap_or(1);
        (self.lines / row_lines).max(1)
    }

    fn move_selection(&mut self, by: isize) -> Reply<O> {
        if self.matched == 0 {
            return Reply::Consumed;
        }
        let last = self.matched - 1;
        let to = self.selected.saturating_add_signed(by).min(last);
        self.select(to);
        Reply::Consumed
    }

    /// Jump to the first row of the next (or previous) section, wrapping
    /// around at the ends.
    /// Whether the rows shown fall in more than one section, for the keys
    /// that step between them.
    pub fn has_sections(&self) -> bool {
        self.section_starts.len() > 1
    }

    fn move_section(&mut self, forward: bool) -> Reply<O> {
        let count = self.section_starts.len();
        if count <= 1 || self.matched == 0 {
            return Reply::Consumed;
        }
        let current = self
            .section_starts
            .partition_point(|&start| start <= self.selected)
            .saturating_sub(1);
        let next = match forward {
            true => (current + 1) % count,
            false => (current + count - 1) % count,
        };
        let target = self.section_starts[next].min(self.matched - 1);
        self.select(target);
        Reply::Consumed
    }

    /// Select the match `to`, scrolling to keep it in view. Its key is read
    /// from the rows on screen before the scroll, which are what it is
    /// among; a row past them is found by the matcher.
    fn select(&mut self, to: usize) {
        self.moved = true;
        self.placed = true;
        self.accept_held = false;
        self.selected = to;
        self.selected_key = self.held_row(to).map(|shown| shown.row.key);
        self.first = scroll_to_show(self.first, to, self.fit());
        // Held rows scroll at once; the matcher's answer only moves the
        // margin along.
        self.request_rows();
    }

    /// Run `Enter` on the rows of the query typed: at once when they came
    /// within [`ACCEPT_PATIENCE`], else held until they do, a later tick
    /// handing back what it ran.
    fn accept(&mut self) -> Reply<O> {
        if !self.catch_up() {
            self.accept_held = true;
            return Reply::Consumed;
        }
        self.accept_now()
    }

    fn accept_now(&mut self) -> Reply<O> {
        if matches!(self.source.matching(), Matching::Answer) {
            let query = self.query().to_string();
            return match self.source.answer(&query) {
                Some(outcome) => Reply::Run(outcome),
                None => Reply::Consumed,
            };
        }
        let Some(row) = self.selected_key else {
            return Reply::Consumed;
        };
        // A source may give `Enter` a meaning of its own on a row: the
        // browser steps up from its `../` rather than opening it.
        if let Some(reply) = self.source_key(&Key::new(KeyCode::Enter, Mods::NONE)) {
            return reply;
        }
        let Some(first) = self.source.actions(row).into_iter().next() else {
            return Reply::Consumed;
        };
        self.run(first.id, row)
    }

    /// Take in what the source and the matcher sent since the last tick,
    /// waiting up to [`ACCEPT_PATIENCE`] for the answer to a query typed
    /// since, so the selection is on the rows the query shows: a query a
    /// source matching by itself has not been fed yet, its typing pause not
    /// over, is fed now, and its rows waited for as well, until they are
    /// matched or the source ends with none. Says whether they came in
    /// time.
    fn catch_up(&mut self) -> bool {
        let refed = self.due.take().is_some();
        if refed {
            self.refeed(true);
        }
        let deadline = Instant::now() + ACCEPT_PATIENCE;
        // Whether the rows shown are the refed source's, matched.
        let mut fresh = !refed;
        loop {
            self.take_batches();
            fresh |= self.take_fresh_matches().1;
            let answered = self.awaited.is_none() && fresh;
            if answered || self.matcher.is_none() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(SETTLE_POLL);
        }
    }

    /// Take in the matcher's newest answer: whether one came, and whether
    /// it is fresh, answering every command sent with rows to show or the
    /// source done with none.
    fn take_fresh_matches(&mut self) -> (bool, bool) {
        let Some(reply) = self.matcher.as_mut().and_then(Matcher::poll) else {
            return (false, false);
        };
        let current = reply.current;
        self.apply(reply);
        (
            true,
            current && (!self.shown.is_empty() || self.feed.is_none()),
        )
    }

    /// What the source makes of `key` on the selected row, when it takes it.
    /// A key that types no text (`Tab` stepping into a folder) acts on the
    /// rows the query shows, so the picker catches up with the query first.
    fn source_key(&mut self, key: &Key) -> Option<Reply<O>> {
        if !types_text(key) {
            self.catch_up();
        }
        let query = self.query().to_string();
        match self.source.key(key, self.selected_key, &query)? {
            SourceKey::Done(outcome) => Some(Reply::Run(outcome)),
            SourceKey::Refeed => {
                self.refeed(true);
                Some(Reply::Consumed)
            }
            SourceKey::Reset => {
                self.field.set_text("");
                self.moved = false;
                self.placed = false;
                if let Some(matcher) = &mut self.matcher {
                    matcher.set_query("");
                }
                self.refeed(true);
                Some(Reply::Consumed)
            }
            SourceKey::Stay => Some(Reply::Consumed),
        }
    }

    fn run(&mut self, action: ActionId, row: RowKey) -> Reply<O> {
        let query = self.query().to_string();
        match self.source.run(action, row, &query) {
            Some(outcome) => Reply::Run(outcome),
            None => Reply::Consumed,
        }
    }

    fn open_menu(&mut self) -> Reply<O> {
        let Some(row) = self.selected_key else {
            return Reply::Consumed;
        };
        let actions = self.source.actions(row);
        if actions.is_empty() {
            return Reply::Consumed;
        }
        self.menu = Some(ActionMenu {
            actions,
            filter: focused_field(),
            row,
            selected: 0,
        });
        Reply::Consumed
    }

    fn act_in_menu(&mut self, act: PickerAct) -> Reply<O> {
        let Some(menu) = &mut self.menu else {
            return Reply::Ignored;
        };
        let count = menu.kept().len();
        match act {
            PickerAct::Accept => {
                let chosen = menu.kept().get(menu.selected).map(|action| action.id);
                let row = menu.row;
                self.menu = None;
                match chosen {
                    Some(action) => self.run(action, row),
                    None => Reply::Consumed,
                }
            }
            PickerAct::Close | PickerAct::ActionMenu => {
                self.menu = None;
                Reply::Consumed
            }
            PickerAct::Next | PickerAct::PageDown => {
                menu.selected = (menu.selected + 1).min(count.saturating_sub(1));
                Reply::Consumed
            }
            PickerAct::Previous | PickerAct::PageUp => {
                menu.selected = menu.selected.saturating_sub(1);
                Reply::Consumed
            }
            PickerAct::HistoryNext
            | PickerAct::HistoryPrevious
            | PickerAct::NextSection
            | PickerAct::PreviousSection
            | PickerAct::Save
            | PickerAct::TogglePanel => Reply::Ignored,
        }
    }

    fn step_history(&mut self, back: bool, now: Instant) -> Reply<O> {
        if self.history.is_empty() {
            return Reply::Consumed;
        }
        let at = match (self.history_at, back) {
            (None, true) => {
                self.live_query = self.query().to_string();
                Some(0)
            }
            (None, false) => None,
            (Some(at), true) => Some((at + 1).min(self.history.len() - 1)),
            (Some(0), false) => None,
            (Some(at), false) => Some(at - 1),
        };
        self.history_at = at;
        let text = match at {
            Some(at) => self.history[at].clone(),
            None => self.live_query.clone(),
        };
        self.field.set_text(&text);
        self.query_changed(now);
        Reply::Consumed
    }

    fn save(&mut self) -> Reply<O> {
        if self.matched == 0 {
            return Reply::NothingToSave;
        }
        if let Some(matcher) = &mut self.matcher {
            matcher.request_matched();
            self.saving = true;
        }
        Reply::Consumed
    }

    fn toggle_panel(&mut self, now: Instant) -> Reply<O> {
        if self.source.preview_kind() == PreviewKind::Panel {
            self.panel = !self.panel;
            self.previewed = None;
            self.preview_due = Some(now);
        }
        Reply::Consumed
    }

    /// What the picker offers now: the action menu where the selected row
    /// has more than one action, the panel where it has one, saving where
    /// it can.
    fn hints(&self) -> Vec<PickerAct> {
        let has_menu = self
            .selected_key
            .is_some_and(|row| self.source.actions(row).len() > 1);
        let has_panel = self.source.preview_kind() == PreviewKind::Panel;
        [
            (has_menu, PickerAct::ActionMenu),
            (has_panel, PickerAct::TogglePanel),
            (self.matched > 0, PickerAct::Save),
        ]
        .into_iter()
        .filter_map(|(offered, act)| offered.then_some(act))
        .collect()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Whether `key` types text into the query: a character, alone or with
/// Shift.
fn types_text(key: &Key) -> bool {
    matches!(key.code, KeyCode::Char(_)) && (key.mods == Mods::NONE || key.mods == Mods::SHIFT)
}

/// `row` as a line of rows saved: its label, then its description (a
/// file's directory, a document's kind) where it has one.
fn saved_line(row: &Row) -> String {
    match row.description.is_empty() {
        true => row.label.clone(),
        false => format!("{}{SAVED_DESCRIPTION_GAP}{}", row.label, row.description),
    }
}

/// The letters lit in either of `a` and `b`, each once, in order.
fn merged(a: &Highlights, b: Highlights) -> Highlights {
    let join = |one: &[usize], mut two: Vec<usize>| {
        two.extend_from_slice(one);
        two.sort_unstable();
        two.dedup();
        two
    };
    let mut columns = b.columns;
    columns.resize_with(columns.len().max(a.columns.len()), Vec::new);
    let columns = columns
        .into_iter()
        .enumerate()
        .map(|(at, two)| join(a.columns.get(at).map_or(&[][..], Vec::as_slice), two))
        .collect();
    Highlights {
        columns,
        description: join(&a.description, b.description),
        detail: join(&a.detail, b.detail),
        hint: join(&a.hint, b.hint),
        keywords: join(&a.keywords, b.keywords),
        label: join(&a.label, b.label),
    }
}

/// A query field with the keyboard, so it draws its caret.
fn focused_field() -> TextField {
    let mut field = TextField::new();
    field.set_focused(true);
    field
}

/// A matcher for rows met as `matching` says, on a worker calling `wake`
/// or on the calling thread without one; `None` for a picker whose query
/// is the answer.
fn new_matcher(matching: Matching, wake: Option<Box<dyn Fn() + Send>>) -> Option<Matcher> {
    let on = match matching {
        Matching::Answer => return None,
        Matching::BySource(on) | Matching::Words(on) => on,
    };
    let mut matcher = match wake {
        Some(wake) => Matcher::threaded(on, wake),
        None => Matcher::synchronous(on),
    };
    if matches!(matching, Matching::BySource(_)) {
        matcher.unscored();
    }
    Some(matcher)
}

// ========================================================================
// SessionView Implementations
// ========================================================================

impl SessionView {
    /// What the picker is headed by, and why its source failed, if it did.
    pub fn heading(&self) -> String {
        match &self.error {
            Some(error) => format!("{}: {error}", self.title),
            None => self.title.clone(),
        }
    }

    /// Where the selected row stands among the matches, `2/10`, and whether
    /// more are coming or the cap stopped them (in `strings`' words): what a
    /// view shows beside the heading, apart from it so a long heading never
    /// cuts it short. Empty for a picker with no rows at all.
    pub fn count(&self, strings: &Strings) -> String {
        let mut count = String::new();
        if self.total > 0 {
            let at = self.position.map_or(0, |at| at + 1);
            count.push_str(&format!("{at}/{}", self.matched));
        }
        match self.status {
            Status::Capped => {
                count.push(' ');
                count.push_str(&strings.picker_capped);
            }
            Status::Done => {}
            Status::Working => count.push_str(WORKING_MARK),
        }
        count
    }
}

// ========================================================================
// Parked Implementations
// ========================================================================

impl<O, P> Parked<O, P> {
    /// The picker's name.
    pub fn id(&self) -> &'static str {
        self.0.source.id()
    }

    /// The session as it was closed, over `source` in place of its own: a
    /// listing of what the app holds (tabs, documents) is built afresh by the
    /// app, which alone can see it, and read with the query and selection
    /// the session had.
    pub fn resume_with(self, source: Box<dyn Source<O, P>>) -> PickerSession<O, P> {
        let mut parked = self;
        parked.0.source = source;
        parked.resume()
    }

    /// The session as it was closed: a listing reads its rows again and
    /// selects the same row if it is still there; a search goes on past the
    /// rows it has.
    pub fn resume(self) -> PickerSession<O, P> {
        let mut picker = *self.0;
        picker.moved = true;
        match picker.source.resume() {
            Resume::Continue => {
                picker.source.refresh();
                picker.refeed(false);
            }
            Resume::Never | Resume::Reread => picker.refeed(true),
        }
        picker
    }
}

// ========================================================================
// ActionMenu Implementations
// ========================================================================

impl ActionMenu {
    /// The actions the filter keeps, in order.
    fn kept(&self) -> Vec<Action> {
        let query = Query::parse(self.filter.text());
        self.actions
            .iter()
            .filter(|action| query.score_text(&action.title).is_some())
            .cloned()
            .collect()
    }

    fn view(&self) -> MenuView {
        MenuView {
            actions: self.kept(),
            filter: self.filter.text().to_string(),
            selected: self.selected,
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::harness::{
        Clock, FakeOutcome, FakeSource, PICK, Picked, Script, batch, open, rows,
    };
    use super::super::row::MatchOn;
    use super::*;
    use crate::testing::TestWindow;

    /// The label of the row selected, if one is on screen.
    fn selected(picker: &PickerSession<FakeOutcome, String>) -> Option<String> {
        let view = picker.view();
        view.selected.map(|at| view.rows[at].row.label.clone())
    }

    /// The replies to `script`'s keys, fed to `picker` on `clock`.
    fn run(
        picker: &mut PickerSession<FakeOutcome, String>,
        clock: &mut Clock,
        script: &str,
    ) -> Vec<Reply<FakeOutcome>> {
        let mut window = TestWindow::new(400, 300);
        Script::parse(script).run(picker, clock, &mut window.cx())
    }

    /// A picker matching on its own thread, as an app opens one.
    fn open_threaded(source: FakeSource) -> PickerSession<FakeOutcome, String> {
        PickerSession::with_wake(
            Box::new(source),
            PickerMemory::default(),
            Some(Box::new(|| {})),
        )
    }

    /// `key` with no modifier.
    fn plain(code: KeyCode) -> Key {
        Key::new(code, Mods::NONE)
    }

    #[test]
    fn test_a_move_past_the_screen_shows_the_next_rows_before_the_matcher_answers() {
        let labels: Vec<String> = (0..100).map(|at| format!("row {at:02}")).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut picker = open(FakeSource::rows(&labels));
        let now = Instant::now();
        picker.set_lines(10);
        picker.tick(now);
        for _ in 0..12 {
            picker.act(PickerAct::Next, 10, now);
        }
        // No tick: what is drawn now comes from the rows already held.
        let view = picker.view();
        assert_eq!(selected(&picker).as_deref(), Some("row 12"));
        assert_eq!(view.rows[0].row.label, "row 03", "scrolled by the move");
        assert_eq!(
            view.selected,
            Some(9),
            "the selection at the bottom of the screen"
        );
        picker.tick(now);
        assert_eq!(
            selected(&picker).as_deref(),
            Some("row 12"),
            "the answer agrees"
        );
        assert_eq!(picker.view().rows[0].row.label, "row 03");
    }

    #[test]
    fn test_the_count_says_where_the_selected_row_stands_among_the_matches() {
        let mut picker = open(FakeSource::rows(&["apple", "apricot", "banana"]));
        let mut clock = Clock::new();
        run(&mut picker, &mut clock, "tick");
        assert_eq!(picker.view().count(&Strings::english()), "1/3");
        picker.act(PickerAct::Next, 10, clock.now());
        picker.tick(clock.now());
        assert_eq!(
            picker.view().count(&Strings::english()),
            "2/3",
            "moves with the selection"
        );
        run(&mut picker, &mut clock, "a p tick");
        assert_eq!(
            picker.view().count(&Strings::english()),
            "1/2",
            "out of the matches, not every row"
        );
        run(&mut picker, &mut clock, "z z tick");
        assert_eq!(
            picker.view().count(&Strings::english()),
            "0/0",
            "nothing matches"
        );
    }

    #[test]
    fn test_the_count_says_more_rows_are_coming_and_none_for_no_rows() {
        let (source, feed) = FakeSource::stream();
        let mut picker = open(source);
        let mut clock = Clock::new();
        run(&mut picker, &mut clock, "tick");
        assert_eq!(
            picker.view().count(&Strings::english()),
            " …",
            "no rows yet, more coming"
        );
        feed.send_batch(batch(&["a"], 0));
        run(&mut picker, &mut clock, "tick");
        assert_eq!(picker.view().count(&Strings::english()), "1/1 …");
    }

    #[test]
    fn test_settling_waits_for_the_first_rows_of_a_threaded_matcher() {
        let mut picker = open_threaded(FakeSource::rows(&["a", "b", "c"]));
        assert!(picker.settle(Duration::from_secs(5)));
        assert_eq!(
            picker.view().rows.len(),
            3,
            "drawn first with its rows, not empty"
        );
    }

    #[test]
    fn test_settling_a_picker_with_no_rows_does_not_wait_out_its_patience() {
        let started = Instant::now();
        let mut picker = open_threaded(FakeSource::rows(&[]));
        assert!(picker.settle(Duration::from_secs(5)));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "the idle answer ends it"
        );
    }

    #[test]
    fn test_settling_a_stream_that_gives_nothing_yet_gives_up_at_its_patience() {
        let (source, _feed) = FakeSource::stream();
        let mut picker = open_threaded(source);
        assert!(!picker.settle(Duration::from_millis(20)));
        assert!(picker.view().rows.is_empty());
    }

    #[test]
    fn test_a_picker_opens_before_its_rows_arrive() {
        let (source, _feed) = FakeSource::stream();
        let picker = open(source);
        let view = picker.view();
        assert_eq!(view.title, "Fake");
        assert_eq!(view.status, Status::Working);
        assert!(view.rows.is_empty());
    }

    #[test]
    fn test_the_selection_stays_on_its_row_as_rows_arrive() {
        let (source, feed) = FakeSource::stream();
        let mut picker = open(source);
        let mut clock = Clock::new();
        feed.send(&["xa", "ya"], 0);
        run(&mut picker, &mut clock, "a C-n");
        assert_eq!(selected(&picker).as_deref(), Some("ya"));
        let line = picker.view().selected;
        feed.send(&["a"], 5);
        run(&mut picker, &mut clock, "tick");
        assert_eq!(
            picker.view().matched,
            3,
            "the better match came in above it"
        );
        assert_eq!(selected(&picker).as_deref(), Some("ya"));
        assert_eq!(
            picker.view().selected,
            line,
            "and the view did not move under it"
        );
    }

    #[test]
    fn test_before_moving_the_selection_stays_on_the_best_match() {
        let (source, feed) = FakeSource::stream();
        let mut picker = open(source);
        let mut clock = Clock::new();
        feed.send(&["xa", "ya"], 0);
        run(&mut picker, &mut clock, "a");
        feed.send(&["a"], 5);
        run(&mut picker, &mut clock, "tick");
        assert_eq!(selected(&picker).as_deref(), Some("a"));
    }

    #[test]
    fn test_accept_runs_the_selected_rows_first_action() {
        let mut picker = open(FakeSource::rows(&["one", "two"]));
        let replies = run(&mut picker, &mut Clock::new(), "C-n RET");
        let picked = Picked {
            action: PICK,
            row: RowKey(1),
        };
        assert_eq!(
            replies,
            [Reply::Consumed, Reply::Run(FakeOutcome::Picked(picked))]
        );
    }

    #[test]
    fn test_accept_right_after_typing_runs_the_query_s_best_match_not_the_old_one() {
        for threaded in [false, true] {
            let source = FakeSource::rows(&["apple", "banana"]);
            let mut picker = match threaded {
                true => open_threaded(source),
                false => open(source),
            };
            picker.settle(Duration::from_secs(5));
            picker.tick(Instant::now());
            assert_eq!(selected(&picker).as_deref(), Some("apple"));
            let mut window = TestWindow::new(400, 300);
            let now = Instant::now();
            for c in "ban".chars() {
                picker.key(plain(KeyCode::Char(c)), &mut window.cx(), now);
            }
            let picked = Picked {
                action: PICK,
                row: RowKey(1),
            };
            assert_eq!(
                picker.act(PickerAct::Accept, 10, now),
                Reply::Run(FakeOutcome::Picked(picked)),
                "threaded: {threaded}"
            );
        }
    }

    #[test]
    fn test_the_action_menu_runs_the_action_chosen_and_esc_goes_back() {
        let source = FakeSource::rows(&["one"]).actions(&["open", "beside", "kill"]);
        let mut picker = open(source);
        let mut clock = Clock::new();
        let replies = run(&mut picker, &mut clock, "<f4> C-n RET");
        let picked = Picked {
            action: ActionId("beside"),
            row: RowKey(0),
        };
        assert_eq!(replies[2], Reply::Run(FakeOutcome::Picked(picked)));
        run(&mut picker, &mut clock, "<f4> ESC");
        assert!(
            picker.view().menu.is_none(),
            "Esc closes the menu, not the picker"
        );
        let picked = Picked {
            action: ActionId("open"),
            row: RowKey(0),
        };
        assert_eq!(
            run(&mut picker, &mut clock, "RET"),
            [Reply::Run(FakeOutcome::Picked(picked))]
        );
    }

    #[test]
    fn test_a_click_selects_in_the_action_menu_while_it_is_open() {
        let source = FakeSource::rows(&["one", "two"]).actions(&["open", "beside", "kill"]);
        let mut picker = open(source);
        let mut clock = Clock::new();
        run(&mut picker, &mut clock, "<f4>");
        picker.select_shown(2);
        let picked = Picked {
            action: ActionId("kill"),
            row: RowKey(0),
        };
        assert_eq!(
            run(&mut picker, &mut clock, "RET"),
            [Reply::Run(FakeOutcome::Picked(picked))],
            "the menu's third entry, on the row the menu was opened over"
        );
    }

    #[test]
    fn test_typing_filters_the_action_menu() {
        let source = FakeSource::rows(&["one"]).actions(&["open", "beside", "kill"]);
        let mut picker = open(source);
        let replies = run(&mut picker, &mut Clock::new(), "<f4> k RET");
        let picked = Picked {
            action: ActionId("kill"),
            row: RowKey(0),
        };
        assert_eq!(replies[2], Reply::Run(FakeOutcome::Picked(picked)));
    }

    #[test]
    fn test_a_picker_whose_query_is_the_answer_hands_it_on() {
        let mut picker = open(FakeSource::rows(&[]).matching(Matching::Answer));
        let replies = run(&mut picker, &mut Clock::new(), "h i RET");
        assert_eq!(
            replies[2],
            Reply::Run(FakeOutcome::Answered("hi".to_string()))
        );
    }

    #[test]
    fn test_enter_or_tab_right_after_typing_feeds_the_query_it_acts_on() {
        for (script, then) in [("x y RET", "Enter"), ("x y <tab>", "Tab")] {
            let source = FakeSource::rows(&["a"]).matching(Matching::BySource(MatchOn::LABEL));
            let log = source.log();
            let mut picker = open(source);
            run(&mut picker, &mut Clock::new(), script);
            assert_eq!(
                log.lock().unwrap().fed,
                ["", "xy"],
                "{then} before the pause"
            );
        }
    }

    #[test]
    fn test_enter_right_after_typing_waits_for_a_slow_source_s_rows_for_the_query() {
        const ANSWER_DELAY: Duration = Duration::from_millis(40);
        let source = FakeSource::rows(&["apple", "banana"]).answering_late(ANSWER_DELAY);
        let mut picker = open_threaded(source);
        picker.settle(Duration::from_secs(5));
        picker.tick(Instant::now());
        assert_eq!(selected(&picker).as_deref(), Some("apple"));
        let mut window = TestWindow::new(400, 300);
        let now = Instant::now();
        for c in "ban".chars() {
            picker.key(plain(KeyCode::Char(c)), &mut window.cx(), now);
        }
        let picked = Picked {
            action: PICK,
            row: RowKey(1),
        };
        assert_eq!(
            picker.act(PickerAct::Accept, 10, now),
            Reply::Run(FakeOutcome::Picked(picked)),
            "the row the query matches, not the one shown before it"
        );
    }

    /// A picker over a source slower than Enter's patience, opened and
    /// settled on its first rows, with `typed` typed and Enter pressed.
    fn held_enter(typed: &str) -> (PickerSession<FakeOutcome, String>, Reply<FakeOutcome>) {
        let source =
            FakeSource::rows(&["apple", "banana", "bandana"]).answering_late(ACCEPT_PATIENCE * 2);
        let mut picker = open_threaded(source);
        picker.settle(Duration::from_secs(5));
        picker.tick(Instant::now());
        let mut window = TestWindow::new(400, 300);
        let now = Instant::now();
        for c in typed.chars() {
            picker.key(plain(KeyCode::Char(c)), &mut window.cx(), now);
        }
        let reply = picker.act(PickerAct::Accept, 10, now);
        (picker, reply)
    }

    /// What the ticks hand back until `wait` passes.
    fn outcome_within(
        picker: &mut PickerSession<FakeOutcome, String>,
        wait: Duration,
    ) -> Option<FakeOutcome> {
        let end = Instant::now() + wait;
        while Instant::now() < end {
            if let Some(outcome) = picker.tick(Instant::now()).outcome {
                return Some(outcome);
            }
            std::thread::sleep(SETTLE_POLL);
        }
        None
    }

    #[test]
    fn test_enter_before_a_slow_source_s_rows_runs_once_they_come() {
        let (mut picker, reply) = held_enter("banana");
        assert_eq!(reply, Reply::Consumed, "held, not run on the old rows");
        let picked = Picked {
            action: PICK,
            row: RowKey(1),
        };
        assert_eq!(
            outcome_within(&mut picker, Duration::from_secs(5)),
            Some(FakeOutcome::Picked(picked))
        );
    }

    #[test]
    fn test_typing_after_a_held_enter_drops_it() {
        let (mut picker, reply) = held_enter("ban");
        assert_eq!(reply, Reply::Consumed);
        let mut window = TestWindow::new(400, 300);
        picker.key(plain(KeyCode::Char('d')), &mut window.cx(), Instant::now());
        assert_eq!(outcome_within(&mut picker, ACCEPT_PATIENCE * 6), None);
    }

    #[test]
    fn test_a_source_matching_by_itself_is_fed_once_the_typing_pauses() {
        let source = FakeSource::rows(&["a"]).matching(Matching::BySource(MatchOn::LABEL));
        let log = source.log();
        let mut picker = open(source);
        let mut clock = Clock::new();
        run(&mut picker, &mut clock, "x y");
        assert_eq!(log.lock().unwrap().fed, [""], "not while typing");
        run(&mut picker, &mut clock, "tick");
        assert_eq!(log.lock().unwrap().fed, ["", "xy"]);
    }

    #[test]
    fn test_save_hands_over_the_matched_rows_in_order() {
        let mut picker = open(FakeSource::rows(&["xb", "b", "c"]).saving());
        let mut clock = Clock::new();
        run(&mut picker, &mut clock, "b");
        picker.act(PickerAct::Save, 10, clock.now());
        let tick = picker.tick(clock.now());
        assert_eq!(
            tick.outcome,
            Some(FakeOutcome::Saved(vec![RowKey(1), RowKey(0)]))
        );
    }

    #[test]
    fn test_a_picker_with_no_saving_of_its_own_saves_its_rows_as_lines() {
        let mut picker = open(FakeSource::rows(&["xb", "b", "c"]));
        let mut clock = Clock::new();
        run(&mut picker, &mut clock, "b");
        picker.act(PickerAct::Save, 10, clock.now());
        let tick = picker.tick(clock.now());
        assert_eq!(tick.outcome, None);
        assert_eq!(
            tick.saved,
            Some(SavedLines {
                lines: vec!["b".to_string(), "xb".to_string()],
                name: "Fake".to_string(),
                query: "b".to_string(),
            })
        );
    }

    #[test]
    fn test_a_seed_is_replaced_by_typing_and_cleared_by_a_deletion() {
        let now = Instant::now();
        let mut window = TestWindow::new(400, 300);
        let mut picker = open(FakeSource::rows(&["foo", "bar"]));
        picker.seed("foo", now);
        assert_eq!(picker.query(), "foo");
        picker.key(plain(KeyCode::Char('b')), &mut window.cx(), now);
        assert_eq!(picker.query(), "b");

        let mut picker = open(FakeSource::rows(&["foo"]));
        picker.seed("foo", now);
        picker.key(plain(KeyCode::Backspace), &mut window.cx(), now);
        assert_eq!(picker.query(), "", "the whole seed goes");
    }

    #[test]
    fn test_a_paste_types_at_the_caret_over_a_seed_and_requeries() {
        let now = Instant::now();
        let mut picker = open(FakeSource::rows(&["foo", "bar"]));
        picker.seed("foo", now);
        picker.paste("ba", now);
        assert_eq!(picker.query(), "ba", "over the selected seed");
        picker.paste("r\n", now);
        assert_eq!(picker.query(), "bar", "a line break left out");
    }

    #[test]
    fn test_moving_in_a_seed_keeps_it_to_edit() {
        let now = Instant::now();
        let mut window = TestWindow::new(400, 300);
        let mut picker = open(FakeSource::rows(&["foo"]));
        picker.seed("foo", now);
        picker.key(plain(KeyCode::Right), &mut window.cx(), now);
        picker.key(plain(KeyCode::Char('x')), &mut window.cx(), now);
        assert_eq!(picker.query(), "foox");
    }

    #[test]
    fn test_a_seed_never_replaces_a_query_already_there() {
        let now = Instant::now();
        let mut window = TestWindow::new(400, 300);
        let mut picker = open(FakeSource::rows(&["foo"]));
        picker.key(plain(KeyCode::Char('b')), &mut window.cx(), now);
        picker.seed("foo", now);
        assert_eq!(picker.query(), "b");
    }

    #[test]
    fn test_a_picker_with_no_rows_showing_has_nothing_to_save() {
        let mut picker = open(FakeSource::rows(&["a"]));
        let replies = run(&mut picker, &mut Clock::new(), "z z z tick C-S-s");
        assert_eq!(replies.last(), Some(&Reply::NothingToSave));
    }

    #[test]
    fn test_f6_shows_and_hides_the_panel_and_a_live_picker_keeps_its_preview() {
        let mut panel = open(FakeSource::rows(&["a"]).preview(PreviewKind::Panel));
        let mut clock = Clock::new();
        assert!(panel.view().panel);
        run(&mut panel, &mut clock, "<f6>");
        assert!(!panel.view().panel);
        let mut live = open(FakeSource::rows(&["a"]).preview(PreviewKind::Live));
        run(&mut live, &mut clock, "tick");
        run(&mut live, &mut clock, "<f6>");
        assert_eq!(
            live.tick(clock.now()).preview,
            None,
            "F6 changes nothing in a live picker"
        );
    }

    #[test]
    fn test_the_selected_row_is_previewed_once_the_selection_rests() {
        let mut picker = open(FakeSource::rows(&["a", "b"]).preview(PreviewKind::Panel));
        let mut clock = Clock::new();
        assert_eq!(
            picker.tick(clock.now()).preview,
            None,
            "not before the pause"
        );
        clock.advance(PREVIEW_PAUSE);
        let shown = PreviewUpdate::Show("row 0".to_string());
        assert_eq!(picker.tick(clock.now()).preview, Some(shown));
        assert_eq!(picker.tick(clock.now()).preview, None, "once per row");
    }

    #[test]
    fn test_a_failing_source_keeps_its_rows_and_says_why() {
        let (source, feed) = FakeSource::stream();
        let mut picker = open(source);
        feed.send(&["a", "b"], 0);
        feed.send_batch(Batch {
            done: true,
            error: Some("rg missing".to_string()),
            ..Batch::default()
        });
        run(&mut picker, &mut Clock::new(), "tick");
        let view = picker.view();
        assert_eq!(view.error.as_deref(), Some("rg missing"));
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.status, Status::Done);
    }

    #[test]
    fn test_paging_moves_by_the_rows_that_fit_in_the_lines() {
        let two_lines: Vec<Row> = rows(&["a"; 20])
            .into_iter()
            .zip(0..)
            .map(|(row, key)| Row {
                key: RowKey(key),
                ..row.with_detail("text")
            })
            .collect();
        let (source, feed) = FakeSource::stream();
        let mut picker = open(source);
        let mut clock = Clock::new();
        feed.send_batch(Batch {
            rows: two_lines,
            ..Batch::default()
        });
        run(&mut picker, &mut clock, "tick");
        picker.act(PickerAct::PageDown, 10, clock.now());
        picker.tick(clock.now());
        assert_eq!(
            picker.view().selected.map(|at| at + picker.first),
            Some(5),
            "ten lines hold five"
        );
    }

    #[test]
    fn test_a_resumed_listing_reads_again_and_selects_the_same_row() {
        let source = FakeSource::rows(&["a", "b", "c"]);
        let log = source.log();
        let mut picker = open(source);
        let mut clock = Clock::new();
        run(&mut picker, &mut clock, "C-n C-n");
        let mut picker = picker.park().map(Parked::resume).unwrap();
        picker.tick(clock.now());
        picker.tick(clock.now());
        assert_eq!(log.lock().unwrap().fed.len(), 2);
        assert_eq!(selected(&picker).as_deref(), Some("c"));
    }

    #[test]
    fn test_a_resumed_search_keeps_its_rows_and_goes_on() {
        let (source, feed) = FakeSource::stream();
        let source = source.resume(Resume::Continue);
        let log = source.log();
        let mut picker = open(source);
        let mut clock = Clock::new();
        feed.send_batch(batch(&["a", "b"], 0));
        run(&mut picker, &mut clock, "tick");
        let mut picker = picker.park().map(Parked::resume).unwrap();
        picker.tick(clock.now());
        assert_eq!(log.lock().unwrap().refreshed, 1);
        assert_eq!(picker.view().total, 2, "the rows it had are kept");
    }

    #[test]
    fn test_a_session_resumed_over_a_fresh_source_reads_it_with_its_query() {
        let mut picker = open(FakeSource::rows(&["xa", "ya"]));
        let mut clock = Clock::new();
        run(&mut picker, &mut clock, "a C-n");
        let parked = picker.park().unwrap();
        let fresh = FakeSource::rows(&["xa", "ya", "za"]);
        let mut picker = parked.resume_with(Box::new(fresh));
        picker.tick(clock.now());
        picker.tick(clock.now());
        assert_eq!(picker.query(), "a");
        assert_eq!(picker.view().matched, 3);
        assert_eq!(selected(&picker).as_deref(), Some("ya"));
    }

    #[test]
    fn test_a_picker_preselected_on_a_row_starts_on_it() {
        let mut picker = open(FakeSource::rows(&["a", "b", "c"]));
        picker.preselect(RowKey(2));
        picker.tick(Instant::now());
        assert_eq!(selected(&picker).as_deref(), Some("c"));
    }

    #[test]
    fn test_a_picker_opened_on_its_last_row_shows_the_rows_above_once_it_has_room() {
        let mut picker = open(FakeSource::rows(&["a", "b", "c", "d"]));
        picker.set_lines(1);
        picker.preselect(RowKey(3));
        picker.tick(Instant::now());
        assert_eq!(selected(&picker).as_deref(), Some("d"));
        picker.set_lines(10);
        picker.tick(Instant::now());
        let shown: Vec<String> = picker
            .view()
            .rows
            .iter()
            .map(|shown| shown.row.label.clone())
            .collect();
        assert_eq!(shown, ["a", "b", "c", "d"], "no empty room under d");
        assert_eq!(selected(&picker).as_deref(), Some("d"));
    }

    #[test]
    fn test_a_picker_that_knew_its_room_and_starts_on_its_last_row_fills_it() {
        let labels: Vec<String> = (0..200).map(|n| n.to_string()).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut picker = open(FakeSource::rows(&labels));
        picker.set_lines(10);
        picker.preselect(RowKey(199));
        for _ in 0..4 {
            picker.tick(Instant::now());
        }
        let shown: Vec<String> = picker
            .view()
            .rows
            .iter()
            .map(|shown| shown.row.label.clone())
            .collect();
        assert_eq!(shown.first().map(String::as_str), Some("190"), "{shown:?}");
        assert_eq!(selected(&picker).as_deref(), Some("199"));
    }

    #[test]
    fn test_a_batch_may_say_which_row_to_start_on() {
        let (source, feed) = FakeSource::stream();
        let mut picker = open(source);
        feed.send_batch(Batch {
            select: Some(RowKey(2)),
            ..batch(&["a", "b", "c"], 0)
        });
        picker.tick(Instant::now());
        picker.tick(Instant::now());
        assert_eq!(selected(&picker).as_deref(), Some("c"));
    }

    #[test]
    fn test_a_session_that_answered_cannot_be_parked() {
        let picker = open(FakeSource::rows(&["a"]).resume(Resume::Never));
        assert!(picker.park().is_none());
    }

    #[test]
    fn test_the_key_hints_name_only_what_the_picker_offers() {
        let mut bare = open(FakeSource::rows(&["a"]));
        bare.tick(Instant::now());
        assert_eq!(
            bare.view().hints,
            [PickerAct::Save],
            "every picker with rows saves them"
        );
        let full = FakeSource::rows(&["a"])
            .actions(&["open", "beside"])
            .preview(PreviewKind::Panel)
            .saving();
        let mut full = open(full);
        full.tick(Instant::now());
        assert_eq!(
            full.view().hints,
            [
                PickerAct::ActionMenu,
                PickerAct::TogglePanel,
                PickerAct::Save
            ]
        );
    }
}
