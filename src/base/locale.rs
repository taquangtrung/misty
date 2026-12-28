//! What the C library knows of each locale, for [`Region`] and [`Strings`]:
//! found by the names the systems give them, `de_DE.UTF-8`, `de-DE`, or
//! `en_US@rg=dezzzz` for English as set in Germany.

use std::borrow::Cow;

use pure_rust_locales::{Locale, locale_match};

use super::plural::PluralRule;
use super::region::{DateOrder, Region};
use super::strings::Strings;

// ========================================================================
// Constants
// ========================================================================

/// The language most write in countries whose code is not that of their
/// language, for a language and a country the C library has no locale for
/// together. The first country of a language is the one it is taken for
/// alone.
const COUNTRY_LANGUAGES: &[(&str, &str)] = &[
    ("AE", "ar"),
    ("AM", "hy"),
    ("AR", "es"),
    ("AT", "de"),
    ("AU", "en"),
    ("BE", "nl"),
    ("BR", "pt"),
    ("BY", "be"),
    ("CA", "en"),
    ("CH", "de"),
    ("CL", "es"),
    ("CN", "zh"),
    ("CO", "es"),
    ("CZ", "cs"),
    ("DK", "da"),
    ("EE", "et"),
    ("EG", "ar"),
    ("GB", "en"),
    ("GE", "ka"),
    ("GR", "el"),
    ("HK", "zh"),
    ("IE", "en"),
    ("IL", "he"),
    ("IN", "hi"),
    ("IR", "fa"),
    ("JP", "ja"),
    ("KR", "ko"),
    ("KZ", "kk"),
    ("LK", "si"),
    ("MX", "es"),
    ("MY", "ms"),
    ("NG", "en"),
    ("NO", "nb"),
    ("NZ", "en"),
    ("PE", "es"),
    ("PH", "en"),
    ("PK", "ur"),
    ("RS", "sr"),
    ("SA", "ar"),
    ("SE", "sv"),
    ("SG", "en"),
    ("SI", "sl"),
    ("TW", "zh"),
    ("UA", "uk"),
    ("US", "en"),
    ("VE", "es"),
    ("VN", "vi"),
    ("ZA", "en"),
];

/// The country English is taken for alone, not the first that has it.
const ENGLISH_COUNTRY: (&str, &str) = ("en", "US");

/// What a Mac puts before the country whose formats the user chose.
const COUNTRY_CHOSEN: &str = "rg=";

/// The letters of a country's code.
const COUNTRY_LETTERS: usize = 2;

/// The marks that may stand between a date's parts, and the one taken where
/// words or blanks do.
const DATE_SEPARATORS: [char; 3] = ['/', '.', '-'];
const PLAIN_SEPARATOR: char = '/';

/// How the C library writes a date as ISO 8601 does.
const ISO_FORMAT: &str = "%F";

/// The Sunday the C library counts the days of the week from; some of its
/// locales count from the Monday after.
const COUNTED_SUNDAY: i64 = 19_971_130;

/// The days of a week, and Sunday among them from Monday.
const WEEK_DAYS: i64 = 7;
const SUNDAY: i64 = 6;

// ========================================================================
// Region Implementations
// ========================================================================

impl Region {
    /// How the region of `locale`, a name such as `de_DE`, `en-GB`, or
    /// `ja_JP.UTF-8`, writes dates and numbers; `None` for one that no data
    /// is there for. A country without data for this language is taken as
    /// its own language has it, and a language without a country as where
    /// most speak it.
    pub fn of(locale: &str) -> Option<Self> {
        let locale = find(locale)?;
        let (date_order, date_separator) = date_format(locale_match!(locale => LC_TIME::D_FMT));
        let point: &str = locale_match!(locale => LC_NUMERIC::DECIMAL_POINT);
        let week: Option<&[i64]> = locale_match!(locale => LC_TIME::WEEK);
        let first: Option<i64> = locale_match!(locale => LC_TIME::FIRST_WEEKDAY);
        let counted_from = match week.and_then(|week| week.get(1)) {
            Some(&COUNTED_SUNDAY) | None => SUNDAY,
            Some(_) => 0,
        };
        let first_weekday = (counted_from + first.unwrap_or(1) - 1).rem_euclid(WEEK_DAYS);
        Some(Self {
            date_order,
            date_separator,
            decimal_point: point.chars().next().unwrap_or(Self::ISO.decimal_point),
            first_weekday: first_weekday as u8,
        })
    }
}

// ========================================================================
// Strings Implementations
// ========================================================================

impl Strings {
    /// These words with the names of the months and days, and the rule for
    /// plurals, of the language of `locale`, a name such as `de_DE` or
    /// `pt-BR`; as they were for one that no data is there for.
    pub fn with_dates_of(mut self, locale: &str) -> Self {
        let Some(found) = find(locale) else {
            return self;
        };
        let beside_a_day: &[&'static str] = locale_match!(found => LC_TIME::MON);
        let alone: Option<&[&'static str]> = locale_match!(found => LC_TIME::ALT_MON);
        for (month, name) in self.months.iter_mut().zip(alone.unwrap_or(beside_a_day)) {
            *month = Cow::Borrowed(name);
        }
        let from_sunday: &[&'static str] = locale_match!(found => LC_TIME::ABDAY);
        for (weekday, name) in self
            .weekdays
            .iter_mut()
            .zip(from_sunday.iter().cycle().skip(1))
        {
            *weekday = Cow::Borrowed(name.trim_end_matches('.'));
        }
        self.plural = PluralRule::of(locale);
        self
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The locale named `name` by some system, or the nearest there is.
fn find(name: &str) -> Option<Locale> {
    let (name, extra) = name.split_once('@').unwrap_or((name, ""));
    let name = name.split('.').next().unwrap_or(name).replace('-', "_");
    let mut parts = name.split('_');
    let language = parts.next()?.to_ascii_lowercase();
    let is_country = |part: &&str| part.len() == COUNTRY_LETTERS;
    let chosen = extra
        .strip_prefix(COUNTRY_CHOSEN)
        .and_then(|chosen| chosen.get(..COUNTRY_LETTERS));
    let country = chosen
        .or_else(|| parts.find(is_country))
        .map(str::to_ascii_uppercase);
    let get = |name: &str| Locale::try_from(name).ok();
    let Some(country) = country else {
        let (english, america) = ENGLISH_COUNTRY;
        let most = COUNTRY_LANGUAGES
            .iter()
            .find(|(_, spoken)| *spoken == language);
        return match language == english {
            true => get(&format!("{english}_{america}")),
            false => get(&format!("{language}_{}", language.to_ascii_uppercase()))
                .or_else(|| get(&format!("{language}_{}", most?.0))),
        };
    };
    // The script or dialect, `sr_RS@latin`.
    get(&format!("{language}_{country}@{extra}"))
        .or_else(|| get(&format!("{language}_{country}")))
        .or_else(|| {
            let (_, spoken) = COUNTRY_LANGUAGES
                .iter()
                .find(|(code, _)| *code == country)?;
            get(&format!("{spoken}_{country}"))
        })
        .or_else(|| get(&format!("{}_{country}", country.to_ascii_lowercase())))
}

/// The order and the separator of the date that the C library writes by
/// `format`, such as `%d.%m.%Y`; words and names of days are left out.
fn date_format(format: &str) -> (DateOrder, char) {
    let separator = format
        .chars()
        .find(|mark| DATE_SEPARATORS.contains(mark))
        .unwrap_or(PLAIN_SEPARATOR);
    if format == ISO_FORMAT {
        return (Region::ISO.date_order, Region::ISO.date_separator);
    }
    let mut parts = format.split('%').skip(1).filter_map(|part| {
        // After the marks saying how to write it: `%-d`, `%Od`.
        let kind = part.trim_start_matches(['-', '_', '^', 'E', 'O']);
        match kind.chars().next()? {
            'd' | 'e' => Some(DateOrder::DayFirst),
            'b' | 'B' | 'm' => Some(DateOrder::MonthFirst),
            'C' | 'y' | 'Y' => Some(DateOrder::YearFirst),
            _ => None,
        }
    });
    match parts.next() {
        Some(order) => (order, separator),
        None => (Region::ISO.date_order, Region::ISO.date_separator),
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// How `locale` is written: the order of a date and its separator, the
    /// decimal mark, and the first day of the week.
    fn region(locale: &str) -> (DateOrder, char, char, u8) {
        let found = Region::of(locale).expect("data for it");
        (
            found.date_order,
            found.date_separator,
            found.decimal_point,
            found.first_weekday,
        )
    }

    #[test]
    fn test_regions_are_written_as_they_are_there() {
        let (day, month, year) = (
            DateOrder::DayFirst,
            DateOrder::MonthFirst,
            DateOrder::YearFirst,
        );
        assert_eq!(region("de_DE.UTF-8"), (day, '.', ',', 0));
        assert_eq!(region("en-US"), (month, '/', '.', 6));
        assert_eq!(region("en_GB"), (day, '/', '.', 0));
        assert_eq!(region("ja_JP"), (year, '/', '.', 6), "between words");
        assert_eq!(region("sv-SE"), (year, '-', ',', 0));
        assert_eq!(region("ar_EG"), (day, '/', '.', 5), "from Saturday");
    }

    #[test]
    fn test_a_name_without_its_own_data_finds_the_nearest() {
        assert_eq!(region("en_DE"), region("de_DE"), "English in Germany");
        assert_eq!(region("en_US@rg=dezzzz"), region("de_DE"), "as a Mac says");
        assert_eq!(region("en-SE"), region("sv_SE"), "not Northern Sami");
        assert_eq!(region("zh-Hans-CN"), region("zh_CN"), "past the script");
        assert_eq!(region("de"), region("de_DE"));
        assert_eq!(region("en"), region("en_US"));
        assert_eq!(region("ja"), region("ja_JP"));
        assert_eq!(Region::of("C"), None);
        assert_eq!(Region::of(""), None);
        assert_eq!(Region::of("xx-YY"), None);
    }

    #[test]
    fn test_months_and_days_are_named_as_alone_from_monday() {
        let polish = Strings::english().with_dates_of("pl_PL");
        assert_eq!(polish.months[0], "styczeń", "not \"stycznia\"");
        assert_eq!((&*polish.weekdays[0], &*polish.weekdays[6]), ("pon", "nie"));
        assert_eq!(polish.plural, PluralRule::Polish);
        assert_eq!(polish.close, "Close", "other words stay");
        let french = Strings::english().with_dates_of("fr_FR");
        assert_eq!(french.weekdays[0], "lun", "without its point");
    }
}
