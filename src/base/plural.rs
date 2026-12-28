//! [`PluralRule`]: which form of a word a language puts beside a count,
//! after the rules of the Unicode CLDR for whole numbers.

// ========================================================================
// Data Structures
// ========================================================================

/// Which form of a word goes beside a count: one of a few rules, each shared
/// by many languages, naming its forms in the order a template gives them
/// ([`Strings::fill`](crate::Strings::fill)). [`PluralRule::of`] finds a
/// language's.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PluralRule {
    /// Six forms: for none, one, two, few (ending in 03 to 10), many
    /// (ending in 11 to 99), and the others. Arabic.
    Arabic,
    /// Three forms: for one, 2 to 4, and the others. Czech and Slovak.
    Czech,
    /// Three forms: for those ending in 1 but not 11, those ending in 2 to 4
    /// but not 12 to 14, and the others. Russian, Ukrainian, Belarusian,
    /// Serbian, Croatian, and Bosnian.
    EastSlavic,
    /// Three forms: for one, two, and the others. Hebrew.
    Hebrew,
    /// Three forms: for none and those ending in 0 or 11 to 19, those ending
    /// in 1, and the others. Latvian.
    Latvian,
    /// Three forms: for those ending in 1 but not 11 to 19, those ending in
    /// 2 to 9 but not 12 to 19, and the others. Lithuanian.
    Lithuanian,
    /// One form for every count. Chinese, Japanese, Korean, Vietnamese,
    /// Thai, and Indonesian among them.
    Never,
    /// Two forms: for one, and the others. English, German, and most other
    /// languages of Europe.
    #[default]
    One,
    /// Three forms: for one, those ending in 2 to 4 but not 12 to 14, and
    /// the others. Polish.
    Polish,
    /// Three forms: for one, none and those ending in 01 to 19, and the
    /// others. Romanian.
    Romanian,
    /// Four forms: for those ending in 01, 02, 03 and 04, and the others.
    /// Slovenian.
    Slovenian,
    /// Two forms: for none and one, and the others. French, Brazilian
    /// Portuguese, Hindi, Bengali, and Persian among them.
    ZeroOne,
}

// ========================================================================
// PluralRule Implementations
// ========================================================================

impl PluralRule {
    /// The rule of the language of `locale`, such as `de`, `pl_PL`, or
    /// `pt-BR`; [`PluralRule::One`] for one it does not know.
    pub fn of(locale: &str) -> Self {
        let language = locale.split(['_', '-', '.', '@']).next().unwrap_or(locale);
        match language.to_ascii_lowercase().as_str() {
            "ar" => Self::Arabic,
            "cs" | "sk" => Self::Czech,
            "be" | "bs" | "hr" | "ru" | "sr" | "uk" => Self::EastSlavic,
            "he" | "iw" => Self::Hebrew,
            "lv" => Self::Latvian,
            "lt" => Self::Lithuanian,
            "id" | "ja" | "km" | "ko" | "lo" | "ms" | "my" | "th" | "vi" | "yue" | "zh" => {
                Self::Never
            }
            "pl" => Self::Polish,
            "mo" | "ro" => Self::Romanian,
            "sl" => Self::Slovenian,
            "pt" if !locale.ends_with("PT") => Self::ZeroOne,
            "am" | "as" | "bn" | "fa" | "fr" | "gu" | "hi" | "hy" | "kn" | "zu" => Self::ZeroOne,
            _ => Self::One,
        }
    }

    /// Which of the rule's forms goes beside `count`, from 0.
    pub(crate) fn form(self, count: u64) -> usize {
        let (last, last_two) = (count % 10, count % 100);
        let is_teen = (11..=19).contains(&last_two);
        let is_few = (2..=4).contains(&last) && !(12..=14).contains(&last_two);
        match self {
            Self::Arabic => match (count, last_two) {
                (0..=2, _) => count as usize,
                (_, 3..=10) => 3,
                (_, 11..=99) => 4,
                _ => 5,
            },
            Self::Czech => match count {
                1 => 0,
                2..=4 => 1,
                _ => 2,
            },
            Self::EastSlavic => match (last, last_two) {
                (1, two) if two != 11 => 0,
                _ if is_few => 1,
                _ => 2,
            },
            Self::Hebrew => match count {
                1 => 0,
                2 => 1,
                _ => 2,
            },
            Self::Latvian => match last {
                _ if last == 0 || is_teen => 0,
                1 => 1,
                _ => 2,
            },
            Self::Lithuanian => match last {
                _ if last == 0 || is_teen => 2,
                1 => 0,
                _ => 1,
            },
            Self::Never => 0,
            Self::One => usize::from(count != 1),
            Self::Polish => match count {
                1 => 0,
                _ if is_few => 1,
                _ => 2,
            },
            Self::Romanian => match (count, last_two) {
                (1, _) => 0,
                (0, _) | (_, 1..=19) => 1,
                _ => 2,
            },
            Self::Slovenian => match last_two {
                1 => 0,
                2 => 1,
                3 | 4 => 2,
                _ => 3,
            },
            Self::ZeroOne => usize::from(count > 1),
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The forms `rule` puts beside `counts`.
    fn forms<const N: usize>(rule: PluralRule, counts: [u64; N]) -> [usize; N] {
        counts.map(|count| rule.form(count))
    }

    #[test]
    fn test_each_rule_picks_the_form_its_language_does() {
        let russian = forms(PluralRule::EastSlavic, [0, 1, 2, 5, 11, 12, 21, 22, 111]);
        assert_eq!(russian, [2, 0, 1, 2, 2, 2, 0, 1, 2]);
        let polish = forms(PluralRule::Polish, [0, 1, 2, 5, 12, 21, 22]);
        assert_eq!(polish, [2, 0, 1, 2, 2, 2, 1], "21 unlike Russian");
        let czech = forms(PluralRule::Czech, [0, 1, 4, 5, 22]);
        assert_eq!(czech, [2, 0, 1, 2, 2]);
        let arabic = forms(PluralRule::Arabic, [0, 1, 2, 3, 11, 100, 103]);
        assert_eq!(arabic, [0, 1, 2, 3, 4, 5, 3]);
        let lithuanian = forms(PluralRule::Lithuanian, [0, 1, 2, 11, 21, 22, 30]);
        assert_eq!(lithuanian, [2, 0, 1, 2, 0, 1, 2]);
        let latvian = forms(PluralRule::Latvian, [0, 1, 2, 11, 21, 30]);
        assert_eq!(latvian, [0, 1, 2, 0, 1, 0]);
        let romanian = forms(PluralRule::Romanian, [0, 1, 2, 19, 20, 101]);
        assert_eq!(romanian, [1, 0, 1, 1, 2, 1]);
        let slovenian = forms(PluralRule::Slovenian, [0, 1, 2, 3, 5, 101]);
        assert_eq!(slovenian, [3, 0, 1, 2, 3, 0]);
        assert_eq!(forms(PluralRule::ZeroOne, [0, 1, 2]), [0, 0, 1]);
        assert_eq!(forms(PluralRule::One, [0, 1, 2]), [1, 0, 1]);
    }

    #[test]
    fn test_a_locale_has_the_rule_of_its_language() {
        assert_eq!(PluralRule::of("pl_PL.UTF-8"), PluralRule::Polish);
        assert_eq!(PluralRule::of("pt-BR"), PluralRule::ZeroOne);
        assert_eq!(PluralRule::of("pt_PT"), PluralRule::One);
        assert_eq!(PluralRule::of("zh-Hans-CN"), PluralRule::Never);
        assert_eq!(PluralRule::of("de"), PluralRule::One);
    }
}
