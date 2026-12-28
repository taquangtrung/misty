//! [`Region`]: how the user's region writes dates and numbers and on which
//! day its weeks start, carried by the [`Theme`](super::theme::Theme) so
//! every widget writes them alike. The names of the months and days are
//! words, so they are among the [`Strings`](super::strings::Strings).

// ========================================================================
// Constants
// ========================================================================

/// The mark before decimals as Rust writes them.
const WRITTEN_POINT: char = '.';

/// The days of a week.
const WEEK_DAYS: u8 = 7;

// ========================================================================
// Data Structures
// ========================================================================

/// How the user's region writes dates and numbers, and when its weeks
/// start. [`Region::ISO`], the built-in themes' own, writes `2026-12-08`
/// and `1.5` and starts weeks on Monday. With the `locale` feature,
/// `Region::system` is the user's:
///
/// ```
/// use misty::{DateOrder, Region, Theme};
///
/// let theme = Theme {
///     region: Region {
///         date_order: DateOrder::DayFirst,
///         date_separator: '.',
///         decimal_point: ',',
///         ..Region::ISO
///     },
///     ..Theme::dark()
/// };
/// assert_eq!(theme.region.number(1.5, 2), "1,50");
/// ```
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Region {
    /// The order a date's parts are written in.
    pub date_order: DateOrder,
    /// What stands between a date's parts.
    pub date_separator: char,
    /// The mark before a number's decimals.
    pub decimal_point: char,
    /// The day weeks start on: 0 for Monday, 6 for Sunday, as
    /// [`CalendarDate::weekday`](crate::widgets::CalendarDate::weekday)
    /// counts.
    pub first_weekday: u8,
}

/// The order the parts of a date are written in.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DateOrder {
    /// The day, the month, the year: `08.12.2026`.
    DayFirst,
    /// The month, the day, the year: `12/08/2026`.
    MonthFirst,
    /// The year, the month, the day: `2026-12-08`.
    YearFirst,
}

// ========================================================================
// Region Implementations
// ========================================================================

impl Region {
    /// As the standard ISO 8601 writes dates and starts weeks, decimals
    /// after a point.
    pub const ISO: Self = Self {
        date_order: DateOrder::YearFirst,
        date_separator: '-',
        decimal_point: WRITTEN_POINT,
        first_weekday: 0,
    };

    /// `number` written with as many `decimals`: `1,50` for 1.5 and two of
    /// them, where decimals come after a comma.
    pub fn number(&self, number: f64, decimals: usize) -> String {
        let written = format!("{number:.decimals$}");
        match self.decimal_point {
            WRITTEN_POINT => written,
            point => written.replace(WRITTEN_POINT, point.encode_utf8(&mut [0; 4])),
        }
    }

    /// The column of a week the day `weekday` (0 for Monday) is in.
    pub(crate) fn week_column(&self, weekday: u8) -> usize {
        usize::from((weekday + WEEK_DAYS - self.first_weekday % WEEK_DAYS) % WEEK_DAYS)
    }

    /// The day of the week, 0 for Monday, in each column of a week.
    pub(crate) fn weekdays(&self) -> impl Iterator<Item = usize> {
        let first = self.first_weekday;
        (0..WEEK_DAYS).map(move |column| usize::from((first + column) % WEEK_DAYS))
    }
}

impl Default for Region {
    fn default() -> Self {
        Self::ISO
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_week_starting_on_sunday_puts_monday_second() {
        let region = Region {
            first_weekday: 6,
            ..Region::ISO
        };
        assert_eq!(region.weekdays().collect::<Vec<_>>(), [6, 0, 1, 2, 3, 4, 5]);
        for (column, weekday) in region.weekdays().enumerate() {
            assert_eq!(region.week_column(weekday as u8), column);
        }
    }

    #[test]
    fn test_only_the_decimal_mark_changes_in_a_number() {
        let region = Region {
            decimal_point: '\u{66b}',
            ..Region::ISO
        };
        assert_eq!(region.number(-12.5, 1), "-12\u{66b}5");
        assert_eq!(region.number(12.0, 0), "12");
    }
}
