//! [`KeyHint`]: a popup listing the keys that may follow a pending key
//! prefix and what each one does, so a user who typed the first key of a
//! sequence can read the rest instead of remembering it.
//!
//! The app tells the popup the prefix its resolver is waiting on after
//! every key and every tick, with a [`KeyHintEntry`] for each key that
//! may follow, from whatever keymap the app resolves keys with. The popup shows only after the prefix has waited a
//! short delay, so a user typing a sequence they know never sees it, and
//! hides as soon as the prefix resolves or is reset (an empty prefix). The
//! delay runs on the event loop's deadlines: [`KeyHint::about_to_wait`],
//! called from
//! [`Application::about_to_wait`](crate::Application::about_to_wait), shows
//! the popup when it is due and returns when it will be.
//!
//! An app that times the hint itself, or names its keys in its own words,
//! shows it at once with [`KeyHint::show`]: a header of its choosing and
//! entries whose keys are written as it writes them
//! ([`KeyHintEntry::written`]).
//!
//! A click on an entry answers [`KeyHintResponse::Activated`], for the app
//! to act as if its key were typed; a click elsewhere while the popup shows
//! answers [`KeyHintResponse::Closed`].
//!
//! The popup is a [`PagedPopup`]: the size of a picker, over the area the
//! app gives it, headed by the prefix (or the app's header), the entries in
//! columns, filled top to bottom then left to right, a page at a time when
//! they take more than one. An entry for an option that is on or off shows a
//! check box ([`KeyHintEntry::with_checked`]); one that leads to more keys
//! is marked `+`. A menu
//! opened on purpose, with switches and commands, is an
//! [`ActionMenu`](super::ActionMenu) instead.

use std::time::{Duration, Instant};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::clock;
use super::super::base::geometry::Rect;
use super::super::base::key::{Key, key_label};
use super::super::base::strings::Strings;
use super::super::base::theme::Theme;
use super::super::input::event::Input;
use super::paged_popup::{PagedEntry, PagedPopup, PagedPopupResponse};

// ========================================================================
// Constants
// ========================================================================

/// How long a prefix waits before the popup shows, unless
/// [`KeyHint::with_delay`] says otherwise.
const DEFAULT_DELAY: Duration = Duration::from_millis(500);

/// What stands before the title of an entry that leads to more keys.
const MORE_KEYS_MARK: &str = "+";

// ========================================================================
// Data Structures
// ========================================================================

/// The key-hint popup of a window. The app owns it and tells it the
/// pending prefix after every key.
#[derive(Clone, Debug)]
pub struct KeyHint {
    /// How long a prefix waits before the popup shows.
    delay: Duration,
    /// What may follow the prefix.
    entries: Vec<KeyHintEntry>,
    /// The header the app named, in place of the prefix's keys, while it
    /// shows the popup itself.
    header: Option<String>,
    /// The keys typed so far, empty when nothing is pending.
    prefix: Vec<Key>,
    /// Whether the popup is showing.
    shown: bool,
    /// When the prefix started waiting, or `None` when nothing is pending.
    since: Option<Instant>,
    /// The popup it is drawn as, which keeps its page and where it went.
    popup: PagedPopup,
}

/// One key that may follow the prefix, and what it does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyHintEntry {
    /// Whether the option the key toggles is on, for an entry that shows a
    /// check box; `None` for one that does not.
    checked: Option<bool>,
    /// Whether more keys may follow this one.
    continues: bool,
    /// The key, as misty names keys or as the app wrote it.
    key: EntryKey,
    /// What typing the key runs, or what it leads to.
    title: String,
}

/// What became of an input offered to a [`KeyHint`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum KeyHintResponse {
    /// The entry at this index was clicked: act as if its key were typed.
    Activated(usize),
    /// A click landed outside the popup while it showed: hide it.
    Closed,
    /// The input was the popup's.
    Handled,
    /// The input was not the popup's.
    Ignored,
}

/// An entry's key.
#[derive(Clone, Debug, Eq, PartialEq)]
enum EntryKey {
    /// A key misty names.
    Key(Key),
    /// A key as the app writes it.
    Written(String),
}

// ========================================================================
// KeyHint Implementations
// ========================================================================

impl KeyHint {
    /// A hidden popup showing after half a second of waiting.
    pub fn new() -> Self {
        Self {
            delay: DEFAULT_DELAY,
            entries: Vec::new(),
            header: None,
            popup: PagedPopup::new(),
            prefix: Vec::new(),
            shown: false,
            since: None,
        }
    }

    /// This popup showing after `delay` of waiting.
    pub fn with_delay(self, delay: Duration) -> Self {
        Self { delay, ..self }
    }

    /// Tells the popup the prefix the app's resolver waits on and what may
    /// follow it. A new prefix restarts the delay, or replaces the entries
    /// at once while the popup shows; the same prefix again changes
    /// nothing; an empty prefix (resolved or reset) hides the popup.
    /// Returns whether what is drawn changed, when the app should redraw.
    pub fn set_pending(&mut self, prefix: &[Key], entries: Vec<KeyHintEntry>) -> bool {
        self.set_pending_at(prefix, entries, clock::now())
    }

    /// Shows the popup at once, headed `header`, listing `entries`: for an
    /// app that times the hint itself and names its prefix in its own
    /// words. [`KeyHint::reset`] hides it. Whether what is drawn changed.
    pub fn show(&mut self, header: impl Into<String>, entries: Vec<KeyHintEntry>) -> bool {
        let header = Some(header.into());
        let changed = !self.shown || self.header != header || self.entries != entries;
        self.header = header;
        self.entries = entries;
        self.prefix.clear();
        self.shown = true;
        self.since = None;
        changed
    }

    /// Hides the popup and forgets the prefix; whether it was showing.
    pub fn reset(&mut self) -> bool {
        self.set_pending(&[], Vec::new())
    }

    /// Describes the popup to screen readers as `id`, while it shows, as
    /// [`PagedPopup::access`] does.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        if self.shown {
            self.popup.access(frame, id);
        }
    }

    /// Does what a screen reader's `action` on the popup described as `id`
    /// asks: a click on an entry is [`KeyHintResponse::Activated`].
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> KeyHintResponse {
        if !self.shown {
            return KeyHintResponse::Ignored;
        }
        match self.popup.access_action(id, action) {
            PagedPopupResponse::Activated(index) => KeyHintResponse::Activated(index),
            PagedPopupResponse::Closed => KeyHintResponse::Closed,
            PagedPopupResponse::Handled => KeyHintResponse::Handled,
            _ => KeyHintResponse::Ignored,
        }
    }

    /// Whether the popup is showing.
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// [`KeyHint::set_pending`] at `now`.
    fn set_pending_at(&mut self, prefix: &[Key], entries: Vec<KeyHintEntry>, now: Instant) -> bool {
        if prefix.is_empty() {
            let was_shown = self.shown;
            self.header = None;
            self.entries.clear();
            self.prefix.clear();
            self.shown = false;
            self.since = None;
            return was_shown;
        }
        if prefix == self.prefix {
            return false;
        }
        self.prefix = prefix.to_vec();
        self.header = None;
        self.entries = entries;
        if !self.shown {
            self.since = Some(now);
        }
        self.shown
    }

    /// Shows the popup if a prefix has waited its delay by `now`; whether
    /// it did.
    fn reveal(&mut self, now: Instant) -> bool {
        let due = self.next_deadline().is_some_and(|deadline| deadline <= now);
        if due {
            self.shown = true;
        }
        due
    }

    /// When the popup is due to show, or `None` when it is showing or
    /// nothing is pending.
    fn next_deadline(&self) -> Option<Instant> {
        match self.shown {
            true => None,
            false => self.since.map(|since| since + self.delay),
        }
    }
}

impl Widget for KeyHint {
    type Output = ();
    type Response = KeyHintResponse;

    /// Answers the pointer while the popup shows, as its [`PagedPopup`]
    /// does: a click on an entry, which one; outside the box, that it should
    /// go; the wheel and Page Down and Page Up turn its pages.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> KeyHintResponse {
        if !self.shown {
            return KeyHintResponse::Ignored;
        }
        match self.popup.handle(input, cx) {
            PagedPopupResponse::Activated(index) => KeyHintResponse::Activated(index),
            PagedPopupResponse::Closed => KeyHintResponse::Closed,
            PagedPopupResponse::Handled => KeyHintResponse::Handled,
            _ => KeyHintResponse::Ignored,
        }
    }

    /// Draws the popup over `area`, when it is showing.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        if !self.shown {
            return;
        }
        let header = match &self.header {
            Some(header) => header.clone(),
            None => key_label(&self.prefix, &theme.strings),
        };
        let entries = self
            .entries
            .iter()
            .map(|entry| entry.paged(&theme.strings))
            .collect();
        self.popup.set_entries(header, entries);
        self.popup.draw(frame, area, theme);
    }

    /// Shows the popup when its delay is up, asking `cx` for a redraw of
    /// its window when it did, and returns when it will be due, for the app's
    /// [`Application::about_to_wait`](crate::Application::about_to_wait)
    /// to hand back.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        if self.reveal(clock::now()) {
            cx.request_redraw();
        }
        self.next_deadline()
    }
}

impl Response for KeyHintResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

impl Default for KeyHint {
    fn default() -> Self {
        Self::new()
    }
}

// ========================================================================
// KeyHintEntry Implementations
// ========================================================================

impl KeyHintEntry {
    /// An entry for `key`, which runs `title` and, when `continues`, may
    /// also be followed by more keys.
    pub fn new(key: Key, title: impl Into<String>, continues: bool) -> Self {
        Self {
            checked: None,
            continues,
            key: EntryKey::Key(key),
            title: title.into(),
        }
    }

    /// An entry for the key the app writes as `key` (`C-x`, `SPC`), which
    /// runs `title` and, when `continues`, may be followed by more keys.
    pub fn written(key: impl Into<String>, title: impl Into<String>, continues: bool) -> Self {
        Self {
            checked: None,
            continues,
            key: EntryKey::Written(key.into()),
            title: title.into(),
        }
    }

    /// This entry for an option that is on or off, showing a check box
    /// before its title, checked when `checked`.
    pub fn with_checked(self, checked: bool) -> Self {
        Self {
            checked: Some(checked),
            ..self
        }
    }

    /// The key as the popup writes it, its modifiers in `strings`' words.
    fn key_label(&self, strings: &Strings) -> String {
        match &self.key {
            EntryKey::Key(key) => key_label(&[*key], strings),
            EntryKey::Written(written) => written.clone(),
        }
    }

    /// The entry as the popup lists it: its key, then its title, marked
    /// when more keys follow, after a check box for an option.
    fn paged(&self, strings: &Strings) -> PagedEntry {
        let title = match self.continues {
            true => format!("{MORE_KEYS_MARK}{}", self.title),
            false => self.title.clone(),
        };
        let entry = PagedEntry::new(self.key_label(strings), title);
        match self.checked {
            Some(checked) => entry.with_checked(checked),
            None => entry,
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::geometry::Point;
    use crate::base::key::{KeyCode, Mods};
    use crate::input::event::{ButtonInput, PointerButton};
    use crate::testing::{TestWindow, drawn_text};

    fn key(c: char) -> Key {
        Key::new(KeyCode::Char(c), Mods::NONE)
    }

    fn entries(count: usize) -> Vec<KeyHintEntry> {
        ('a'..)
            .take(count)
            .map(|c| KeyHintEntry::new(key(c), "run", false))
            .collect()
    }

    #[test]
    fn test_a_shown_popup_is_a_paged_popup_headed_by_its_name() {
        let mut hint = KeyHint::new();
        let entries = vec![
            KeyHintEntry::written("w", "Wrap lines", false).with_checked(true),
            KeyHintEntry::written("z", "Fold", true),
        ];
        hint.show("Toggle", entries);
        let mut frame = crate::app::offscreen::plain_frame(800, 600);
        let area = frame.bounds();
        hint.draw(&mut frame, area, &Theme::dark());
        let (rect, drawn) = hint.popup.drawn().expect("drawn");
        assert!(
            rect.width < area.width,
            "a picker's size, not a strip: {rect:?}"
        );
        assert_eq!(drawn.len(), 2);
        let text = drawn_text(&frame);
        for words in ["Toggle", "Wrap lines", "+Fold", "w", "z"] {
            assert!(
                text.iter().any(|shown| shown == words),
                "{words:?} in {text:?}"
            );
        }
    }

    #[test]
    fn test_more_keys_than_a_page_holds_take_more_pages_and_none_is_left_out() {
        let mut hint = KeyHint::new();
        let many = (0..300)
            .map(|at| KeyHintEntry::written(format!("k{at}"), "run", false))
            .collect();
        hint.show("Many", many);
        let mut frame = crate::app::offscreen::plain_frame(800, 600);
        let area = frame.bounds();
        hint.draw(&mut frame, area, &Theme::dark());
        assert!(hint.popup.page_count() > 1);
        let mut window = TestWindow::new(800, 600);
        let page_down = Input::Key(Key::new(KeyCode::PageDown, Mods::NONE));
        let turned = window.send(&page_down, |input, cx| hint.handle(input, cx));
        assert_eq!(turned, KeyHintResponse::Handled);
        assert_eq!(hint.popup.page(), 1);
    }

    #[test]
    fn test_an_app_shows_its_own_header_and_written_keys_at_once() {
        let mut hint = KeyHint::new();
        let entries = vec![KeyHintEntry::written("SPC f", "Find file", false)];
        assert!(hint.show("Leader", entries.clone()));
        assert!(hint.is_shown(), "no delay");
        assert!(
            !hint.show("Leader", entries),
            "the same again changes nothing"
        );
        let mut frame = crate::app::offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        hint.draw(&mut frame, bounds, &Theme::dark());
        let text = drawn_text(&frame).join("|");
        assert!(text.contains("Leader") && text.contains("SPC f"), "{text}");
        let (rect, drawn) = hint.popup.drawn().expect("drawn");
        let (_, entry) = drawn[0];
        let mut window = TestWindow::new(800, 600);
        let press = |x: f32, y: f32| {
            Input::PointerButton(ButtonInput::press(PointerButton::Left, Point::new(x, y)))
        };
        let click = |hint: &mut KeyHint, window: &mut TestWindow, x, y| {
            window.send(&press(x, y), |input, cx| hint.handle(input, cx))
        };
        assert_eq!(
            click(&mut hint, &mut window, entry.x + 1.0, entry.y + 1.0),
            KeyHintResponse::Activated(0)
        );
        let outside = (rect.x - 5.0, rect.y + rect.height + 5.0);
        assert_eq!(
            click(&mut hint, &mut window, outside.0, outside.1),
            KeyHintResponse::Closed
        );
        assert!(hint.reset());
        assert!(!hint.is_shown());
        assert_eq!(
            click(&mut hint, &mut window, outside.0, outside.1),
            KeyHintResponse::Ignored
        );
    }

    #[test]
    fn test_the_popup_shows_after_the_delay_and_hides_when_the_prefix_resolves() {
        let mut key_hint = KeyHint::new();
        let now = Instant::now();
        assert!(!key_hint.set_pending_at(&[key('g')], entries(2), now));
        assert_eq!(key_hint.next_deadline(), Some(now + DEFAULT_DELAY));
        assert!(!key_hint.reveal(now + DEFAULT_DELAY / 2));
        // The same prefix again does not restart the delay.
        key_hint.set_pending_at(&[key('g')], entries(2), now + DEFAULT_DELAY / 2);
        assert!(key_hint.reveal(now + DEFAULT_DELAY));
        assert!(key_hint.is_shown());
        assert_eq!(key_hint.next_deadline(), None);
        assert!(key_hint.set_pending_at(&[], Vec::new(), now + DEFAULT_DELAY));
        assert!(!key_hint.is_shown());
        assert_eq!(key_hint.next_deadline(), None);
    }

    #[test]
    fn test_a_longer_prefix_switches_at_once_while_shown_and_waits_while_hidden() {
        let mut key_hint = KeyHint::new();
        let now = Instant::now();
        key_hint.set_pending_at(&[key('g')], entries(2), now);
        key_hint.reveal(now + DEFAULT_DELAY);
        let later = now + 2 * DEFAULT_DELAY;
        assert!(key_hint.set_pending_at(&[key('g'), key('z')], entries(1), later));
        assert!(key_hint.is_shown());
        assert_eq!(key_hint.entries.len(), 1);
        key_hint.reset();
        key_hint.set_pending_at(&[key('z')], entries(1), later);
        assert!(!key_hint.is_shown());
        assert_eq!(key_hint.next_deadline(), Some(later + DEFAULT_DELAY));
    }
}
