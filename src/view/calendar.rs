//! [`calendar`]: a month as a grid of weeks, each day a cell listing what
//! falls on it: a schedule, releases, a habit's record.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::super::app::context::EventCx;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::box_style::{Border, BoxStyle};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{KeyCode, Mods};
use super::super::base::region::Region;
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::super::widgets::date_picker::CalendarDate;
use super::super::widgets::label::draw_label;
use super::controls::Callback;
use super::custom::custom;
use super::element::Element;

// ========================================================================
// Constants
// ========================================================================

/// The days of a week, and the columns of the grid.
const WEEK_DAYS: usize = 7;

/// The gap left around each day, in pixels.
const DAY_GAP: f32 = 1.0;

/// How thick the cursor's outline is, in pixels.
const CURSOR_WIDTH: f32 = 2.0;

/// The space around a day's text, in cell widths.
const TEXT_INSET_CELLS: f32 = 0.5;

// ========================================================================
// Data Structures
// ========================================================================

/// One thing falling on a day.
#[derive(Clone, Debug, PartialEq)]
pub struct CalendarEntry<'a> {
    /// What its line says, cut where the day ends.
    pub label: Cow<'a, str>,
    /// The color of its line.
    pub tone: ThemeToken,
}

/// A month's calendar, before it becomes an element. Made by [`calendar`].
pub struct Calendar<'a, A> {
    /// The day the cursor is on, whose month is shown.
    cursor: CalendarDate,
    /// What falls on each day.
    entries: &'a BTreeMap<CalendarDate, Vec<CalendarEntry<'a>>>,
    /// The name screen readers call it by.
    name: Option<&'a str>,
    /// What runs when the cursor moves to a day.
    on_cursor_move: Option<Callback<A, CalendarDate>>,
    /// The day marked as today.
    today: Option<CalendarDate>,
}

/// The calendar as misty keeps it between rebuilds: what it shows and where
/// it was last drawn, for the pointer.
#[derive(Debug, Default)]
struct CalendarWidget {
    /// Where the days were last drawn, below the weekdays.
    area: Rect,
    /// The day the cursor is on, once shown.
    cursor: Option<CalendarDate>,
    /// What falls on each day, as the app last gave it.
    entries: BTreeMap<CalendarDate, Vec<CalendarEntry<'static>>>,
    /// Whether it has the keyboard.
    focused: bool,
    /// How it was last drawn that weeks start, for the pointer.
    region: Region,
    /// The day marked as today.
    today: Option<CalendarDate>,
}

/// What an input did to the calendar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CalendarResponse {
    /// The input was not the calendar's.
    Ignored,
    /// The cursor moved to a day, in another month past this one's ends.
    Moved(CalendarDate),
}

// ========================================================================
// Calendar Implementations
// ========================================================================

impl<'a, A: 'static> Calendar<'a, A> {
    /// Marks `day` as today.
    pub fn today(mut self, day: CalendarDate) -> Self {
        self.today = Some(day);
        self
    }

    /// Names the calendar for screen readers.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// Runs `apply` with the day the user moves the cursor to: by the
    /// arrows a day or a week, Page Up and Page Down a month, Home and End
    /// to the month's ends, or a press. It may be in another month, which
    /// the calendar shows once the app moves its cursor there.
    pub fn on_cursor_move(mut self, apply: impl Fn(&mut A, CalendarDate) + 'static) -> Self {
        self.on_cursor_move = Some(Rc::new(apply));
        self
    }
}

impl<'a, A: 'static> From<Calendar<'a, A>> for Element<'a, A> {
    fn from(calendar: Calendar<'a, A>) -> Self {
        let Calendar {
            cursor,
            entries,
            name,
            on_cursor_move,
            today,
        } = calendar;
        let mut element = custom(CalendarWidget::default)
            .sync(move |widget: &mut CalendarWidget| {
                if widget.entries != *entries {
                    widget.entries = entries
                        .iter()
                        .map(|(day, listed)| (*day, listed.iter().map(owned).collect()))
                        .collect();
                }
                widget.cursor = Some(cursor);
                widget.today = today;
            })
            .on_response(
                |_: &CalendarWidget, response| match response {
                    CalendarResponse::Moved(_) => Some(response),
                    CalendarResponse::Ignored => None,
                },
                move |app: &mut A, response| match (response, &on_cursor_move) {
                    (CalendarResponse::Moved(day), Some(moved)) => moved(app, day),
                    (CalendarResponse::Ignored | CalendarResponse::Moved(_), _) => {}
                },
            );
        if let Some(name) = name {
            element = element.name(name);
        }
        element.into()
    }
}

// ========================================================================
// CalendarResponse Implementations
// ========================================================================

impl Response for CalendarResponse {
    fn is_ignored(&self) -> bool {
        *self == Self::Ignored
    }
}

// ========================================================================
// CalendarWidget Implementations
// ========================================================================

impl CalendarWidget {
    /// The day under `point`, if one is.
    fn day_at(&self, point: Point) -> Option<CalendarDate> {
        let days = month_days(self.cursor?, &self.region);
        let weeks = days.len() / WEEK_DAYS;
        let at = (0..days.len()).find(|at| day_rect(self.area, *at, weeks).contains(point))?;
        days.get(at).copied()
    }
}

impl Widget for CalendarWidget {
    type Output = ();
    type Response = CalendarResponse;

    fn handle(&mut self, input: &Input, _cx: &mut EventCx<'_>) -> CalendarResponse {
        let moved = match input {
            Input::Key(key) if key.mods == Mods::NONE && self.focused => self
                .cursor
                .and_then(|cursor| day_after_key(cursor, key.code)),
            Input::PointerButton(press) if press.pressed && press.button == PointerButton::Left => {
                self.day_at(press.position)
            }
            _ => None,
        };
        moved.map_or(CalendarResponse::Ignored, CalendarResponse::Moved)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let Some(cursor) = self.cursor else {
            return;
        };
        let metrics = frame.cell_metrics();
        let inset = metrics.width * TEXT_INSET_CELLS;
        let muted = theme.color(ThemeToken::Muted);
        let column = area.width / WEEK_DAYS as f32;
        self.region = theme.region;
        for (at, weekday) in theme.region.weekdays().enumerate() {
            let weekday = &theme.strings.weekdays[weekday];
            let left = area.x + column * at as f32 + DAY_GAP + inset;
            draw_label(frame, theme, weekday, Point::new(left, area.y), muted);
        }
        self.area = Rect::new(
            area.x,
            area.y + metrics.height,
            area.width,
            (area.height - metrics.height).max(0.0),
        );
        let days = month_days(cursor, &theme.region);
        let weeks = days.len() / WEEK_DAYS;
        for (at, day) in days.into_iter().enumerate() {
            let rect = day_rect(self.area, at, weeks);
            let is_shown_month = day.month == cursor.month;
            let border = (day == cursor).then(|| Border {
                color: theme.color(ThemeToken::Cursor).into(),
                width: CURSOR_WIDTH,
            });
            let surface = match is_shown_month {
                true => ThemeToken::Surface,
                false => ThemeToken::Background,
            };
            let style = BoxStyle {
                border,
                corner_radius: 0.0,
                fill: theme.color(surface).into(),
                shadow: None,
            };
            frame.draw_box(rect, &style);
            let number = match (Some(day) == self.today, is_shown_month) {
                (true, _) => theme.color(ThemeToken::Accent),
                (false, true) => theme.color(ThemeToken::Foreground),
                (false, false) => muted,
            };
            let entries = self.entries.get(&day).map_or(&[][..], Vec::as_slice);
            let room = (rect.height / metrics.height).floor() as usize;
            frame.clipped(rect, |frame| {
                let line =
                    |at: usize| Point::new(rect.x + inset, rect.y + metrics.height * at as f32);
                draw_label(frame, theme, &day.day.to_string(), line(0), number);
                let (listed, left_out) = fitting(entries.len(), room.saturating_sub(1));
                for (at, entry) in entries[..listed].iter().enumerate() {
                    draw_label(
                        frame,
                        theme,
                        &entry.label,
                        line(at + 1),
                        theme.color(entry.tone),
                    );
                }
                if left_out > 0 && room > 1 {
                    draw_label(
                        frame,
                        theme,
                        &format!("+{left_out}"),
                        line(listed + 1),
                        muted,
                    );
                }
            });
        }
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    fn is_focused(&self) -> bool {
        self.focused
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The month of `cursor` as a grid of whole weeks, which start as
/// [`Theme::region`] has them, filling
/// its room, each day listing its `entries` in their order and how many
/// more there are where they do not fit; the days of the months around it
/// that complete its weeks are dimmed. The cursor's day is outlined.
pub fn calendar<'a, A>(
    cursor: CalendarDate,
    entries: &'a BTreeMap<CalendarDate, Vec<CalendarEntry<'a>>>,
) -> Calendar<'a, A> {
    Calendar {
        cursor,
        entries,
        name: None,
        on_cursor_move: None,
        today: None,
    }
}

/// `entry` holding its own text, to keep past the app's rebuild.
fn owned(entry: &CalendarEntry<'_>) -> CalendarEntry<'static> {
    CalendarEntry {
        label: Cow::Owned(entry.label.clone().into_owned()),
        tone: entry.tone,
    }
}

/// The days of the weeks that `day`'s month falls in, as `region` starts
/// them.
fn month_days(day: CalendarDate, region: &Region) -> Vec<CalendarDate> {
    let first = day.first_of_month();
    let last = first.add_months(1).add_days(-1);
    let before = region.week_column(first.weekday());
    let count = (before + usize::from(last.day)).next_multiple_of(WEEK_DAYS);
    let start = first.first_of_week(region);
    (0..count).map(|at| start.add_days(at as i64)).collect()
}

/// Where the day at `at` of a grid of `weeks` weeks falls in `area`.
fn day_rect(area: Rect, at: usize, weeks: usize) -> Rect {
    let (width, height) = (area.width / WEEK_DAYS as f32, area.height / weeks as f32);
    Rect::new(
        area.x + width * (at % WEEK_DAYS) as f32 + DAY_GAP,
        area.y + height * (at / WEEK_DAYS) as f32 + DAY_GAP,
        (width - 2.0 * DAY_GAP).max(0.0),
        (height - 2.0 * DAY_GAP).max(0.0),
    )
}

/// How many of `count` entries `lines` lines list, and how many are left
/// out, which take a line of their own to say.
fn fitting(count: usize, lines: usize) -> (usize, usize) {
    if count <= lines {
        return (count, 0);
    }
    let listed = lines.saturating_sub(1);
    (listed, count - listed)
}

/// Where `code` moves the cursor from `day`, or `None` if it is not the
/// calendar's key.
fn day_after_key(day: CalendarDate, code: KeyCode) -> Option<CalendarDate> {
    let week = WEEK_DAYS as i64;
    match code {
        KeyCode::Down => Some(day.add_days(week)),
        KeyCode::End => Some(day.first_of_month().add_months(1).add_days(-1)),
        KeyCode::Home => Some(day.first_of_month()),
        KeyCode::Left => Some(day.add_days(-1)),
        KeyCode::PageDown => Some(day.add_months(1)),
        KeyCode::PageUp => Some(day.add_months(-1)),
        KeyCode::Right => Some(day.add_days(1)),
        KeyCode::Up => Some(day.add_days(-week)),
        _ => None,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TreeWindow, access_tree};
    use crate::{App, WindowId};

    /// An app showing a calendar.
    struct Probe {
        /// The day the cursor is on.
        cursor: CalendarDate,
        /// What falls on each day.
        entries: BTreeMap<CalendarDate, Vec<CalendarEntry<'static>>>,
        /// The colors it is drawn in.
        theme: Theme,
    }

    impl App for Probe {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            calendar(self.cursor, &self.entries)
                .on_cursor_move(|probe: &mut Probe, day| probe.cursor = day)
                .name("Schedule")
                .into()
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// The day `text` writes.
    fn day(text: &str) -> CalendarDate {
        CalendarDate::parse(text).expect("a day")
    }

    /// A window showing December 2026, its cursor on the 23rd.
    fn window() -> TreeWindow<Probe> {
        let probe = Probe {
            cursor: day("2026-12-23"),
            entries: BTreeMap::new(),
            theme: Theme::dark(),
        };
        TreeWindow::new(probe, "t", 700, 300)
    }

    #[test]
    fn test_a_months_grid_is_whole_weeks_from_monday() {
        // December 2026 starts on a Tuesday; February 2027 fits four weeks.
        let december = month_days(day("2026-12-23"), &Region::ISO);
        assert_eq!(december.len(), 35);
        assert_eq!(december[0], day("2026-11-30"));
        assert_eq!(december[34], day("2027-01-03"));
        assert_eq!(month_days(day("2027-02-10"), &Region::ISO).len(), 28);
        let from_sunday = Region {
            first_weekday: 6,
            ..Region::ISO
        };
        let december = month_days(day("2026-12-23"), &from_sunday);
        assert_eq!(december[0], day("2026-11-29"));
    }

    #[test]
    fn test_the_keys_move_by_day_week_and_month_across_its_ends() {
        let mut window = window();
        window.press("<tab> <down> <right>");
        assert_eq!(window.app().cursor, day("2026-12-31"));
        window.press("<right>");
        assert_eq!(window.app().cursor, day("2027-01-01"));
        window.press("<pageup> <end>");
        assert_eq!(window.app().cursor, day("2026-12-31"));
    }

    #[test]
    fn test_a_click_moves_the_cursor_to_the_day_under_it() {
        let mut window = window();
        let tree = access_tree(window.frame(), "t");
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("Schedule"))
            .expect("the calendar described");
        let bounds = node.bounds().expect("with bounds");
        let point = Point::new(bounds.x0 as f32 + 5.0, bounds.y1 as f32 - 5.0);
        window.click_at(point, PointerButton::Left);
        assert_eq!(window.app().cursor, day("2026-12-28"), "the last Monday");
    }

    #[test]
    fn test_entries_past_a_days_room_leave_a_line_to_count_them() {
        assert_eq!(fitting(3, 3), (3, 0));
        assert_eq!(fitting(5, 3), (2, 3));
        assert_eq!(fitting(5, 0), (0, 5));
    }
}
