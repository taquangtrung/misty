//! [`DatePicker`]: a month's calendar to choose a day from, in a popup
//! centered in the area it is drawn in: the title, the month with an arrow
//! either side to step it, the days of the week, and the days, the cursor's
//! lit and today's in the accent color.
//!
//! The arrows and `h`, `j`, `k`, `l` move the cursor a day or a week, `[`
//! and `]` or Page Up and Page Down a month, and `t` back to today. Enter
//! chooses the cursor's day ([`DatePickerResponse::Chosen`]), Delete
//! chooses none ([`DatePickerResponse::Cleared`]), and Esc or `C-g` puts it
//! away ([`DatePickerResponse::Closed`]). A click on a day chooses it, one
//! on an arrow steps the month, and one outside the popup puts it away.
//!
//! [`CalendarDate`] is the day it speaks of: a year, a month, and a day of
//! it, written `2026-12-08`.

use std::fmt;

use super::super::app::context::EventCx;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::styled::{Span, StyledText};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::popup::Popup;

// ========================================================================
// Constants
// ========================================================================

/// The months' names, January first.
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The days of the week as the header names them, Monday first.
const WEEKDAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

/// The cells a day takes across, its number and the gap after it.
const DAY_CELLS: usize = 4;

/// The weeks a month's grid always shows, so the popup keeps its size.
const WEEKS: usize = 6;

/// The rows above the days: the title, the month, and the days of the
/// week.
const HEADER_ROWS: usize = 3;

/// The blank cells inside the popup's left and right borders.
const EDGE_CELLS: usize = 1;

/// The arrows stepping the month back and on.
const PREVIOUS_MONTH: &str = "\u{2039}";
const NEXT_MONTH: &str = "\u{203a}";

/// The days of a week.
const WEEK_DAYS: i64 = 7;

// ========================================================================
// Data Structures
// ========================================================================

/// A day of the calendar: a year, a month from 1, and a day of it from 1.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CalendarDate {
    /// The year, as written: 2026.
    pub year: i32,
    /// The month, 1 for January.
    pub month: u8,
    /// The day of the month, from 1.
    pub day: u8,
}

/// A month's calendar to choose a day from: where its cursor is, today,
/// and where it was drawn last.
#[derive(Clone, Debug)]
pub struct DatePicker {
    /// The day the cursor is on.
    cursor: CalendarDate,
    /// Where it was drawn last, for the pointer.
    drawn: Option<Drawn>,
    /// The day under the pointer.
    hovered: Option<CalendarDate>,
    /// What it asks for, over the month.
    title: String,
    /// Today, marked in the accent color.
    today: CalendarDate,
}

/// What became of an input offered to a [`DatePicker`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatePickerResponse {
    /// This day was chosen.
    Chosen(CalendarDate),
    /// No day was chosen, on purpose: a date to take away.
    Cleared,
    /// It was put away with nothing chosen.
    Closed,
    /// It used the input: the cursor or the month moved.
    Handled,
    /// The input was not its own.
    Ignored,
}

/// Where a [`DatePicker`] was drawn, for the pointer.
#[derive(Clone, Debug)]
struct Drawn {
    /// Each day of the grid, where it was drawn.
    days: Vec<(Rect, CalendarDate)>,
    /// The arrow stepping the month on.
    next: Rect,
    /// The arrow stepping the month back.
    previous: Rect,
    /// The whole popup.
    rect: Rect,
}

// ========================================================================
// CalendarDate
// ========================================================================

impl CalendarDate {
    /// The day `day` of month `month` of `year`, if there is one.
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        let real = (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month);
        real.then_some(Self { year, month, day })
    }

    /// The day `text` writes as `2026-12-08`, if it is one.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().splitn(3, '-');
        let year = parts.next()?.parse().ok()?;
        let month = parts.next()?.parse().ok()?;
        let day = parts.next()?.parse().ok()?;
        Self::new(year, month, day)
    }

    /// The day `days` after this one, before it for fewer than none.
    pub fn add_days(self, days: i64) -> Self {
        Self::from_days(self.days() + days)
    }

    /// This day `months` months on, back for fewer than none, the day held
    /// to the month's last.
    pub fn add_months(self, months: i32) -> Self {
        let index = self.year * 12 + i32::from(self.month) - 1 + months;
        let (year, month) = (index.div_euclid(12), (index.rem_euclid(12) + 1) as u8);
        let day = self.day.min(days_in_month(year, month));
        Self { year, month, day }
    }

    /// The day of the week, 0 for Monday.
    pub fn weekday(self) -> u8 {
        // Day 0 of the count, 1970-01-01, was a Thursday.
        (self.days() + 3).rem_euclid(WEEK_DAYS) as u8
    }

    /// The first of its month.
    fn first_of_month(self) -> Self {
        Self { day: 1, ..self }
    }

    /// The days since 1970-01-01, before it for fewer than none.
    fn days(self) -> i64 {
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let of_era = year - era * 400;
        let month = i64::from(self.month);
        let of_year =
            (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
        era * 146_097 + of_cycle - 719_468
    }

    /// The day `days` after 1970-01-01.
    fn from_days(days: i64) -> Self {
        let days = days + 719_468;
        let era = days.div_euclid(146_097);
        let of_era = days - era * 146_097;
        let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_index = (5 * of_year + 2) / 153;
        let day = (of_year - (153 * month_index + 2) / 5 + 1) as u8;
        let month = if month_index < 10 {
            month_index + 3
        } else {
            month_index - 9
        } as u8;
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        Self {
            day,
            month,
            year: year as i32,
        }
    }
}

impl fmt::Display for CalendarDate {
    /// The day as `2026-12-08`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:04}-{:02}-{:02}",
            self.year, self.month, self.day
        )
    }
}

// ========================================================================
// DatePicker
// ========================================================================

impl DatePicker {
    /// A calendar titled `title`, its cursor on `chosen` or else on
    /// `today`, which it marks.
    pub fn new(
        title: impl Into<String>,
        today: CalendarDate,
        chosen: Option<CalendarDate>,
    ) -> Self {
        Self {
            cursor: chosen.unwrap_or(today),
            drawn: None,
            hovered: None,
            title: title.into(),
            today,
        }
    }

    /// The day the cursor is on.
    pub fn cursor(&self) -> CalendarDate {
        self.cursor
    }

    /// Acts on `key`, as the module documentation lists.
    fn press_key(&mut self, key: Key) -> DatePickerResponse {
        let moved = match (key.mods, key.code) {
            (Mods::NONE, KeyCode::Enter | KeyCode::Char(' ')) => {
                return DatePickerResponse::Chosen(self.cursor);
            }
            (Mods::NONE, KeyCode::Delete) => return DatePickerResponse::Cleared,
            (Mods::NONE, KeyCode::Esc) | (Mods::CTRL, KeyCode::Char('g')) => {
                return DatePickerResponse::Closed;
            }
            (Mods::NONE, KeyCode::Left | KeyCode::Char('h')) => self.cursor.add_days(-1),
            (Mods::NONE, KeyCode::Right | KeyCode::Char('l')) => self.cursor.add_days(1),
            (Mods::NONE, KeyCode::Up | KeyCode::Char('k')) => self.cursor.add_days(-WEEK_DAYS),
            (Mods::NONE, KeyCode::Down | KeyCode::Char('j')) => self.cursor.add_days(WEEK_DAYS),
            (Mods::NONE, KeyCode::PageUp | KeyCode::Char('[')) => self.cursor.add_months(-1),
            (Mods::NONE, KeyCode::PageDown | KeyCode::Char(']')) => self.cursor.add_months(1),
            (Mods::NONE, KeyCode::Char('t')) => self.today,
            _ => return DatePickerResponse::Ignored,
        };
        self.cursor = moved;
        DatePickerResponse::Handled
    }

    /// Acts on a press of the left button at `point`, as the module
    /// documentation lists.
    fn press_at(&mut self, point: Point) -> DatePickerResponse {
        let Some(drawn) = &self.drawn else {
            return DatePickerResponse::Ignored;
        };
        if let Some((_, day)) = drawn.days.iter().find(|(rect, _)| rect.contains(point)) {
            return DatePickerResponse::Chosen(*day);
        }
        let step = match (drawn.previous.contains(point), drawn.next.contains(point)) {
            (true, _) => -1,
            (_, true) => 1,
            _ if drawn.rect.contains(point) => return DatePickerResponse::Handled,
            _ => return DatePickerResponse::Closed,
        };
        self.cursor = self.cursor.add_months(step);
        DatePickerResponse::Handled
    }

    /// The days the grid shows: whole weeks from the Monday on or before
    /// the cursor's month's first, [`WEEKS`] of them.
    fn grid(&self) -> Vec<CalendarDate> {
        let first = self.cursor.first_of_month();
        let start = first.add_days(-i64::from(first.weekday()));
        (0..WEEKS as i64 * WEEK_DAYS)
            .map(|offset| start.add_days(offset))
            .collect()
    }
}

impl Widget for DatePicker {
    type Output = ();
    type Response = DatePickerResponse;

    /// Reacts to `input`: the keys, the pointer's hover, and its presses,
    /// as the module documentation lists. Asks for a redraw whenever it
    /// used the input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> DatePickerResponse {
        let response = match input {
            Input::Key(key) => self.press_key(*key),
            Input::PointerMoved(point) => {
                let over = self.drawn.as_ref().and_then(|drawn| {
                    let day = drawn.days.iter().find(|(rect, _)| rect.contains(*point));
                    day.map(|(_, day)| *day)
                });
                match over == self.hovered {
                    true => DatePickerResponse::Ignored,
                    false => {
                        self.hovered = over;
                        DatePickerResponse::Handled
                    }
                }
            }
            Input::PointerButton(button)
                if button.pressed && button.button == PointerButton::Left =>
            {
                self.press_at(button.position)
            }
            _ => DatePickerResponse::Ignored,
        };
        if !response.is_ignored() {
            cx.request_redraw();
        }
        response
    }

    /// Draws the popup in the middle of `area`, in the overlay.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let metrics = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        let inset = Popup::inset(&theme.shape, scale_factor);
        let cols = 7 * DAY_CELLS + 2 * EDGE_CELLS;
        let rows = HEADER_ROWS + WEEKS;
        let width = (cols as f32 * metrics.width + 2.0 * inset).ceil();
        let height = (rows as f32 * metrics.height + 2.0 * inset).ceil();
        let rect = Rect::new(
            (area.x + (area.width - width) / 2.0).round(),
            (area.y + (area.height - height) / 2.0).round(),
            width,
            height,
        );
        let popup = Popup::with_rect(rect);
        popup.draw(frame, theme);
        let content = popup.content(&theme.shape, scale_factor);
        let left = content.x + EDGE_CELLS as f32 * metrics.width;
        let row_y = |row: usize| content.y + row as f32 * metrics.height;
        let cell = |column: f32, row: usize, cells: f32| {
            Rect::new(
                left + column * metrics.width,
                row_y(row),
                cells * metrics.width,
                metrics.height,
            )
        };
        let month = format!(
            "{} {}",
            MONTHS[usize::from(self.cursor.month) - 1],
            self.cursor.year
        );
        let month_column = (7 * DAY_CELLS - month.chars().count()) as f32 / 2.0;
        let previous = cell(0.0, 1, 2.0);
        let next = cell((7 * DAY_CELLS - 2) as f32, 1, 2.0);
        let grid = self.grid();
        let mut days = Vec::with_capacity(grid.len());
        frame.overlay(|frame| {
            let text = |text: &str, token: ThemeToken| {
                StyledText::from(Span::new(text.to_string(), token.into()))
            };
            let write = |frame: &mut Frame, styled: StyledText, at: Rect| {
                frame.draw_text(&styled, Point::new(at.x, at.y), at, theme);
            };
            write(
                frame,
                text(&self.title, ThemeToken::Muted),
                cell(0.0, 0, (7 * DAY_CELLS) as f32),
            );
            write(
                frame,
                text(&month, ThemeToken::Foreground),
                cell(month_column, 1, month.chars().count() as f32),
            );
            write(frame, text(PREVIOUS_MONTH, ThemeToken::Accent), previous);
            write(
                frame,
                text(NEXT_MONTH, ThemeToken::Accent),
                Rect::new(
                    next.x + metrics.width,
                    next.y,
                    metrics.width,
                    metrics.height,
                ),
            );
            for (column, name) in WEEKDAYS.iter().enumerate() {
                let at = cell((column * DAY_CELLS + 1) as f32, 2, 2.0);
                write(frame, text(name, ThemeToken::Muted), at);
            }
            for (index, day) in grid.iter().enumerate() {
                let (column, week) = (index % 7, index / 7);
                let band = cell(
                    (column * DAY_CELLS) as f32,
                    HEADER_ROWS + week,
                    DAY_CELLS as f32,
                );
                let fill = match (*day == self.cursor, Some(*day) == self.hovered) {
                    (true, _) => Some(theme.selected_row),
                    (false, true) => Some(theme.hover),
                    _ => None,
                };
                if let Some(fill) = fill {
                    frame.draw_box(
                        theme.shape.highlight_band(band, scale_factor),
                        &theme.shape.highlight(fill, scale_factor),
                    );
                }
                let token = match (*day == self.today, day.month == self.cursor.month) {
                    (true, _) => ThemeToken::Accent,
                    (false, true) => ThemeToken::Foreground,
                    (false, false) => ThemeToken::Muted,
                };
                let number = format!("{:>2}", day.day);
                let at = cell((column * DAY_CELLS + 1) as f32, HEADER_ROWS + week, 2.0);
                write(frame, text(&number, token), at);
                days.push((band, *day));
            }
        });
        self.drawn = Some(Drawn {
            days,
            next,
            previous,
            rect,
        });
    }
}

impl Response for DatePickerResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// How many days month `month` of `year` has.
fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 31,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::event::ButtonInput;
    use crate::testing::TestWindow;

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::new(year, month, day).expect("a real day")
    }

    fn key(code: KeyCode) -> Input {
        Input::Key(Key::new(code, Mods::NONE))
    }

    #[test]
    fn test_days_count_across_months_years_and_leap_days() {
        assert_eq!(date(2026, 12, 31).add_days(1), date(2027, 1, 1));
        assert_eq!(
            date(2028, 2, 28).add_days(1),
            date(2028, 2, 29),
            "a leap year"
        );
        assert_eq!(
            date(2100, 2, 28).add_days(1),
            date(2100, 3, 1),
            "a century is not"
        );
        assert_eq!(
            date(2026, 1, 31).add_months(1),
            date(2026, 2, 28),
            "held to the month"
        );
        assert_eq!(date(2026, 1, 15).add_months(-1), date(2025, 12, 15));
        assert_eq!(date(2026, 12, 4).weekday(), 4, "a Friday");
        assert_eq!(CalendarDate::parse("2026-12-08"), Some(date(2026, 12, 8)));
        assert_eq!(CalendarDate::parse("2026-02-30"), None, "no such day");
        assert_eq!(date(2026, 3, 7).to_string(), "2026-03-07");
    }

    #[test]
    fn test_the_keys_move_the_cursor_and_choose_or_put_it_away() {
        let mut window = TestWindow::new(600, 400);
        let today = date(2026, 12, 4);
        let mut picker = DatePicker::new("Due", today, None);
        let mut press = |picker: &mut DatePicker, code| {
            window.send(&key(code), |input, cx| picker.handle(input, cx))
        };
        press(&mut picker, KeyCode::Char('l'));
        press(&mut picker, KeyCode::Char('j'));
        assert_eq!(picker.cursor(), date(2026, 12, 12), "a day, then a week on");
        press(&mut picker, KeyCode::Char(']'));
        assert_eq!(picker.cursor(), date(2027, 1, 12), "a month on");
        press(&mut picker, KeyCode::Char('t'));
        assert_eq!(picker.cursor(), today);
        assert_eq!(
            press(&mut picker, KeyCode::Enter),
            DatePickerResponse::Chosen(today)
        );
        assert_eq!(
            press(&mut picker, KeyCode::Delete),
            DatePickerResponse::Cleared
        );
        assert_eq!(press(&mut picker, KeyCode::Esc), DatePickerResponse::Closed);
    }

    #[test]
    fn test_a_click_on_a_day_chooses_it_and_one_outside_puts_it_away() {
        let mut window = TestWindow::new(600, 400);
        let mut picker = DatePicker::new("Due", date(2026, 12, 4), Some(date(2026, 12, 8)));
        let mut frame = crate::app::offscreen::plain_frame(600, 400);
        let area = frame.bounds();
        picker.draw(&mut frame, area, &Theme::dark());
        let drawn = picker.drawn.clone().expect("drawn");
        let (rect, day) = drawn.days[10];
        let mut click = |picker: &mut DatePicker, point: Point| {
            let press = ButtonInput::press(PointerButton::Left, point);
            window.send(&Input::PointerButton(press), |input, cx| {
                picker.handle(input, cx)
            })
        };
        let middle = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        assert_eq!(click(&mut picker, middle), DatePickerResponse::Chosen(day));
        let arrow = Point::new(drawn.next.x + 2.0, drawn.next.y + 2.0);
        assert_eq!(click(&mut picker, arrow), DatePickerResponse::Handled);
        assert_eq!(picker.cursor(), date(2027, 1, 8), "the month stepped on");
        assert_eq!(
            click(&mut picker, Point::new(1.0, 1.0)),
            DatePickerResponse::Closed
        );
        let text = crate::testing::drawn_text(&frame).join("|");
        assert!(
            text.contains("December 2026") && text.contains("Mo"),
            "{text}"
        );
    }
}
