//! What the tests of pickers build on: a source whose rows, batches,
//! failures, actions, and previews a test scripts, and acts and keys fed to a
//! picker in order, on a clock the test moves, so no test waits on a thread.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::super::super::app::context::EventCx;
use super::super::super::base::key::{Key, parse_key_sequence};
use super::act::PickerAct;
use super::history::Recency;
use super::row::{Highlights, MatchOn, Row, RowKey};
use super::session::{PickerMemory, PickerSession, Reply};
use super::source::{Action, ActionId, Batch, Feed, Matching, PreviewKind, Resume, Source};

// ========================================================================
// Constants
// ========================================================================

/// The fake source's one action unless a test gives it more.
pub const PICK: ActionId = ActionId("pick");

/// How far one `tick` step of a script moves its clock: past every pause a
/// picker waits.
const TICK_STEP: Duration = Duration::from_secs(1);

/// How many lines a script's picker shows.
const SCRIPT_LINES: usize = 10;

// ========================================================================
// Data Structures
// ========================================================================

/// A source a test scripts.
pub struct FakeSource {
    /// What each row can do.
    actions: Vec<Action>,
    /// Whether the source saves its rows as an outcome of its own, rather
    /// than leaving them to be saved as lines.
    exports: bool,
    /// The rows of a fixed list, or the batches of a stream sent through
    /// the feed handed back by `stream`.
    fixed: Option<Vec<Row>>,
    /// How long a feed takes to answer, on a thread of its own, with the
    /// fixed rows whose labels hold the query; `None` for at once, with all.
    late: Option<Duration>,
    /// What it was asked.
    log: Arc<Mutex<FakeLog>>,
    /// How its rows meet the query.
    matching: Matching,
    /// Its kind of preview.
    preview: PreviewKind,
    /// What resuming it does.
    resume: Resume,
    /// The batches the test sends, until they are fed.
    stream: Option<mpsc::Receiver<Batch>>,
}

/// What a fake source was asked, for a test to read after the picker took it.
#[derive(Debug, Default)]
pub struct FakeLog {
    /// The queries fed, in order.
    pub fed: Vec<String>,
    /// How many times it was refreshed.
    pub refreshed: usize,
}

/// The line a test sends a streaming fake source's batches down.
pub struct FakeFeed(Sender<Batch>);

/// What a fake source's rows come to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FakeOutcome {
    /// The query typed, as an answer.
    Answered(String),
    /// An action run on a row.
    Picked(Picked),
    /// The rows saved, in order.
    Saved(Vec<RowKey>),
}

/// An action run on a row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Picked {
    /// Which of the row's actions ran.
    pub action: ActionId,
    /// The key of the row it ran on.
    pub row: RowKey,
}

/// Acts, keys, and ticks fed to a picker in order.
pub struct Script(Vec<Step>);

/// One step of a script.
enum Step {
    /// A key typed: its act when it does one by default, else the query's.
    Key(Key),
    /// The clock let pass every pause.
    Tick,
}

/// A clock a test moves.
pub struct Clock(Instant);

// ========================================================================
// FakeSource Implementations
// ========================================================================

impl FakeSource {
    /// A fixed list of `labels`, keyed by their places.
    pub fn rows(labels: &[&str]) -> Self {
        Self::with(Some(rows(labels)), None)
    }

    /// A stream whose batches the test sends down the feed.
    pub fn stream() -> (Self, FakeFeed) {
        let (send, receive) = mpsc::channel();
        (Self::with(None, Some(receive)), FakeFeed(send))
    }

    /// The same source, its rows matched as `matching` says.
    pub fn matching(self, matching: Matching) -> Self {
        Self { matching, ..self }
    }

    /// The same source matching by itself, as a search does: each feed
    /// answers after `delay`, from a thread, with the rows whose labels
    /// hold the query.
    pub fn answering_late(self, delay: Duration) -> Self {
        Self {
            late: Some(delay),
            matching: Matching::BySource(MatchOn::LABEL),
            ..self
        }
    }

    /// The same source, resumed as `resume` says.
    pub fn resume(self, resume: Resume) -> Self {
        Self { resume, ..self }
    }

    /// The same source, previewing as `kind` says: each row its label.
    pub fn preview(self, kind: PreviewKind) -> Self {
        Self {
            preview: kind,
            ..self
        }
    }

    /// The same source, its rows doing `actions`.
    pub fn actions(self, ids: &[&'static str]) -> Self {
        let actions = ids
            .iter()
            .map(|id| Action {
                button: None,
                id: ActionId(id),
                title: id.to_string(),
            })
            .collect();
        Self { actions, ..self }
    }

    /// The same source, saving its rows as an outcome of its own.
    pub fn saving(self) -> Self {
        Self {
            exports: true,
            ..self
        }
    }

    /// What the source was asked, readable once the picker owns it.
    pub fn log(&self) -> Arc<Mutex<FakeLog>> {
        Arc::clone(&self.log)
    }

    fn with(fixed: Option<Vec<Row>>, stream: Option<mpsc::Receiver<Batch>>) -> Self {
        Self {
            actions: vec![Action {
                button: None,
                id: PICK,
                title: PICK.0.to_string(),
            }],
            exports: false,
            fixed,
            late: None,
            log: Arc::default(),
            matching: Matching::Words(MatchOn::LABEL),
            preview: PreviewKind::None,
            resume: Resume::Reread,
            stream,
        }
    }
}

impl FakeSource {
    fn lock(&self) -> std::sync::MutexGuard<'_, FakeLog> {
        self.log
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Source<FakeOutcome, String> for FakeSource {
    fn id(&self) -> &'static str {
        "fake"
    }

    fn title(&self) -> String {
        "Fake".to_string()
    }

    fn matching(&self) -> Matching {
        self.matching
    }

    fn resume(&self) -> Resume {
        self.resume
    }

    fn preview_kind(&self) -> PreviewKind {
        self.preview
    }

    fn feed(&mut self, query: &str) -> Feed {
        self.lock().fed.push(query.to_string());
        if let (Some(delay), Some(rows)) = (self.late, &self.fixed) {
            let matched: Vec<Row> = rows
                .iter()
                .filter(|row| row.label.contains(query))
                .cloned()
                .collect();
            let (send, receive) = mpsc::channel();
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                // A picker gone has nothing to take the rows.
                let _ = send.send(Batch {
                    done: true,
                    rows: matched,
                    ..Batch::default()
                });
            });
            return Feed::Stream(receive);
        }
        match (&self.fixed, self.stream.take()) {
            (_, Some(stream)) => Feed::Stream(stream),
            (Some(rows), None) => Feed::Fixed(rows.clone()),
            (None, None) => Feed::Fixed(Vec::new()),
        }
    }

    fn highlights(&self, _row: &Row, _query: &str) -> Highlights {
        Highlights::default()
    }

    fn actions(&self, _row: RowKey) -> Vec<Action> {
        self.actions.clone()
    }

    fn run(&mut self, action: ActionId, row: RowKey, _query: &str) -> Option<FakeOutcome> {
        Some(FakeOutcome::Picked(Picked { action, row }))
    }

    fn answer(&mut self, query: &str) -> Option<FakeOutcome> {
        Some(FakeOutcome::Answered(query.to_string()))
    }

    fn preview(&self, row: RowKey) -> Option<String> {
        Some(format!("row {}", row.0))
    }

    fn refresh(&mut self) {
        self.lock().refreshed += 1;
    }

    fn export(&self, rows: &[RowKey], _query: &str) -> Option<FakeOutcome> {
        self.exports.then(|| FakeOutcome::Saved(rows.to_vec()))
    }
}

// ========================================================================
// FakeFeed Implementations
// ========================================================================

impl FakeFeed {
    /// Send `labels` as one batch, keyed from `first`.
    pub fn send(&self, labels: &[&str], first: u64) {
        self.send_batch(batch(labels, first));
    }

    /// Send a batch as it is.
    pub fn send_batch(&self, batch: Batch) {
        // A picker gone has nothing to take the batch.
        let _ = self.0.send(batch);
    }
}

// ========================================================================
// Script Implementations
// ========================================================================

impl Script {
    /// Keys in misty's key notation, separated by spaces; `tick` lets the
    /// clock pass every pause.
    pub fn parse(script: &str) -> Self {
        Self(
            script
                .split_whitespace()
                .flat_map(|word| match word {
                    "tick" => vec![Step::Tick],
                    spec => parse_key_sequence(spec)
                        .unwrap_or_else(|_| panic!("not a key: {spec}"))
                        .into_iter()
                        .map(Step::Key)
                        .collect(),
                })
                .collect(),
        )
    }

    /// Feed the steps to `picker` on `clock`, ticking after each, the keys
    /// no act takes typed through `cx`; the replies of the keys, in order.
    pub fn run<O, P>(
        &self,
        picker: &mut PickerSession<O, P>,
        clock: &mut Clock,
        cx: &mut EventCx<'_>,
    ) -> Vec<Reply<O>> {
        let mut replies = Vec::new();
        for step in &self.0 {
            picker.tick(clock.now());
            match step {
                Step::Key(key) => {
                    let reply = match PickerAct::for_default_key(*key) {
                        Some(act) => picker.act(act, SCRIPT_LINES, clock.now()),
                        None => picker.key(*key, cx, clock.now()),
                    };
                    replies.push(reply);
                }
                Step::Tick => clock.advance(TICK_STEP),
            }
            picker.tick(clock.now());
        }
        replies
    }
}

// ========================================================================
// Clock Implementations
// ========================================================================

impl Clock {
    /// A clock at now.
    pub fn new() -> Self {
        Self(Instant::now())
    }

    /// The time on it.
    pub fn now(&self) -> Instant {
        self.0
    }

    /// Move it on by `by`.
    pub fn advance(&mut self, by: Duration) {
        self.0 += by;
    }
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A picker over `source`, matching on the calling thread, with no history
/// and its side panel shown.
pub fn open(source: FakeSource) -> PickerSession<FakeOutcome, String> {
    let memory = PickerMemory {
        history: Vec::new(),
        panel: true,
        recency: Recency::default(),
    };
    PickerSession::synchronous(Box::new(source), memory)
}

/// Rows of `labels`, keyed by their places.
pub fn rows(labels: &[&str]) -> Vec<Row> {
    keyed(labels, 0)
}

/// A batch of `labels`, keyed from `first`.
pub fn batch(labels: &[&str], first: u64) -> Batch {
    Batch {
        rows: keyed(labels, first),
        ..Batch::default()
    }
}

/// A batch of `labels` under the section heading `section`, keyed from
/// `first`, the stream's last when `done`: rows a sectioned picker (Quick
/// Open's Tabs and Files) gets in more than one answer.
pub fn sectioned_batch(section: &str, labels: &[&str], first: u64, done: bool) -> Batch {
    Batch {
        done,
        rows: keyed(labels, first)
            .into_iter()
            .map(|row| row.with_section(section))
            .collect(),
        ..Batch::default()
    }
}

/// Rows of `labels`, keyed from `first`.
fn keyed(labels: &[&str], first: u64) -> Vec<Row> {
    labels
        .iter()
        .zip(first..)
        .map(|(label, key)| Row::new(RowKey(key), *label))
        .collect()
}
