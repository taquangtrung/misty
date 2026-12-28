//! [`Strings`]: the words misty's own widgets show and tell screen readers
//! (a title bar's button names, a tree's loading row, the settings page's
//! hints), carried by the [`Theme`](super::theme::Theme) so an app
//! translates every widget by setting them once.
//!
//! Text the app hands a widget (a dialog's buttons, a list's rows, a
//! checkbox's label) is the app's to translate. Key labels such as
//! `Ctrl+S` take their modifier names from here, and their key names
//! (`S`, `Enter`, `F2`) stay as keyboards print them.

use std::borrow::Cow;

use super::plural::PluralRule;

// ========================================================================
// Constants
// ========================================================================

/// What opens a place for a value in a template, as in
/// `"Could not load: {}"` or `"{0} is also bound to {1}"`.
const PLACE_OPEN: char = '{';

/// What closes a place for a value in a template.
const PLACE_CLOSE: char = '}';

/// What parts the forms of a word beside a count, as in
/// `"{0} {0|day|days} ago"`.
const FORM_BREAK: char = '|';

/// What a theme file names a month and a day of the week by, before its
/// number.
#[cfg(feature = "kdl")]
const MONTH: &str = "month-";
#[cfg(feature = "kdl")]
const WEEKDAY: &str = "weekday-";

// ========================================================================
// Data Structures
// ========================================================================

/// The words misty's widgets show and give screen readers, in one place,
/// so an app in another language translates them all at once:
///
/// ```
/// use std::borrow::Cow;
/// use misty::{Strings, Theme};
///
/// let theme = Theme {
///     strings: Strings {
///         close: Cow::Borrowed("Schließen"),
///         load_failed: Cow::Borrowed("Laden fehlgeschlagen: {}"),
///         ..Strings::english()
///     },
///     ..Theme::dark()
/// };
/// assert_eq!(theme.strings.close, "Schließen");
/// ```
///
/// A template takes a value where it says `{}`, or `{0}`, `{1}`, ... by
/// number when it takes several, so a translation can put each anywhere
/// in its sentence. A word that goes with a count gives its forms, in the
/// order [`Strings::plural`] has them, after the count's number:
/// `"{0} {0|day|days} ago"`. The default is [`Strings::english`].
///
/// Words are added as misty gains widgets, so build a translation with
/// struct-update syntax from a built-in, as above (`..Strings::default()`
/// or `..Strings::english()`): words not yet translated stay in English,
/// and a translation spelled out field by field stops compiling when a
/// word is added.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Strings {
    /// How long ago a moment some days past was: a template, `{0}` taking
    /// the days.
    pub age_days: Cow<'static, str>,
    /// How long ago a moment some hours past was: a template, `{0}` taking
    /// the hours.
    pub age_hours: Cow<'static, str>,
    /// How long ago a moment some minutes past was: a template, `{0}`
    /// taking the minutes.
    pub age_minutes: Cow<'static, str>,
    /// How long ago a moment less than a minute past was.
    pub age_now: Cow<'static, str>,
    /// A breadcrumb's name, for screen readers.
    pub breadcrumb: Cow<'static, str>,
    /// The button that stops capturing a key in the settings page's
    /// keybinding editor.
    pub cancel: Cow<'static, str>,
    /// A title bar's close button, for screen readers.
    pub close: Cow<'static, str>,
    /// The title of the command palette.
    pub command_palette: Cow<'static, str>,
    /// A stepper's minus button, for screen readers.
    pub decrease: Cow<'static, str>,
    /// The find card's case button while letters match in either case.
    pub find_any_case: Cow<'static, str>,
    /// The find card's case button while letters match only in the same
    /// case.
    pub find_match_case: Cow<'static, str>,
    /// The find card's case button while only an uppercase letter in the
    /// query makes the case count.
    pub find_smart_case: Cow<'static, str>,
    /// What screen readers say while hint labels show over targets.
    pub hints: Cow<'static, str>,
    /// A stepper's plus button, for screen readers.
    pub increase: Cow<'static, str>,
    /// What screen readers call the element inspector's card.
    pub inspector: Cow<'static, str>,
    /// The inspector's heading over what screen readers hear.
    pub inspector_accessibility: Cow<'static, str>,
    /// The inspector's label for how an element stands with the keyboard.
    pub inspector_focus: Cow<'static, str>,
    /// What the inspector says of an element that can take the keyboard.
    pub inspector_focusable: Cow<'static, str>,
    /// What the inspector says of the element with the keyboard.
    pub inspector_focused: Cow<'static, str>,
    /// The inspector's heading over where an element is.
    pub inspector_layout: Cow<'static, str>,
    /// The inspector's label for what screen readers call an element.
    pub inspector_name: Cow<'static, str>,
    /// What the inspector says where an element has nothing to tell.
    pub inspector_none: Cow<'static, str>,
    /// The inspector's label for an element's top left corner.
    pub inspector_position: Cow<'static, str>,
    /// The inspector's label for an element's screen reader role.
    pub inspector_role: Cow<'static, str>,
    /// The inspector's label for an element's width and height.
    pub inspector_size: Cow<'static, str>,
    /// The Alt modifier as a key label names it, as in `Alt+X`.
    pub key_alt: Cow<'static, str>,
    /// The settings page's note that the focused command's keys are taken:
    /// a template, `{0}` taking the keys and `{1}` the other commands.
    pub key_conflict: Cow<'static, str>,
    /// The Ctrl modifier as a key label names it, as in `Ctrl+S`.
    pub key_ctrl: Cow<'static, str>,
    /// What the settings page's keybinding editor shows while it waits for
    /// a key.
    pub key_prompt: Cow<'static, str>,
    /// The Shift modifier as a key label names it, as in `Ctrl+Shift+T`.
    pub key_shift: Cow<'static, str>,
    /// The Super (Windows, Command) modifier as a key label names it, as in
    /// `Super+Q`.
    pub key_super: Cow<'static, str>,
    /// What a list's key hints say `g g` does.
    pub list_first_row: Cow<'static, str>,
    /// What a list's key hints say `g j` does.
    pub list_row_down: Cow<'static, str>,
    /// What a list's key hints say `z b` does.
    pub list_row_to_bottom: Cow<'static, str>,
    /// What a list's key hints say `z z` does.
    pub list_row_to_middle: Cow<'static, str>,
    /// What a list's key hints say `z t` does.
    pub list_row_to_top: Cow<'static, str>,
    /// What a list's key hints say `g k` does.
    pub list_row_up: Cow<'static, str>,
    /// A tree row whose children failed to load: a template, `{}` taking
    /// the reason.
    pub load_failed: Cow<'static, str>,
    /// A tree row whose children are still loading.
    pub loading: Cow<'static, str>,
    /// A title bar's maximize button, for screen readers.
    pub maximize: Cow<'static, str>,
    /// A title bar's menu button, for screen readers.
    pub menu: Cow<'static, str>,
    /// A title bar's minimize button, for screen readers.
    pub minimize: Cow<'static, str>,
    /// The months' names, January first, as they stand alone (Polish
    /// "styczeń", not the "stycznia" beside a day).
    pub months: [Cow<'static, str>; 12],
    /// A month over its days: a template, `{0}` taking its name and `{1}`
    /// the year.
    pub month_of_year: Cow<'static, str>,
    /// The button opening a menu of what did not fit (a toolbar's overflow
    /// button, a breadcrumb's ellipsis), for screen readers.
    pub more: Cow<'static, str>,
    /// A tab strip's new-tab button, for screen readers.
    pub new_tab: Cow<'static, str>,
    /// A tab strip's next-tab button, for screen readers.
    pub next_tab: Cow<'static, str>,
    /// What a picker's hints line calls the key that shows a row's actions.
    pub picker_actions: Cow<'static, str>,
    /// What a picker's count ends with once its source stopped at its cap
    /// with rows left: `(capped)`.
    pub picker_capped: Cow<'static, str>,
    /// The one action of a picker that is a list with one thing to do on a
    /// row, such as the command palette's, as its action menu names it.
    pub picker_choose: Cow<'static, str>,
    /// What a picker's hints line calls the key that shows or hides its
    /// side panel.
    pub picker_preview: Cow<'static, str>,
    /// What a picker's hints line calls the key that saves its rows.
    pub picker_save: Cow<'static, str>,
    /// Which form of a word goes beside a count, where a template gives
    /// several.
    pub plural: PluralRule,
    /// A tab strip's previous-tab button, for screen readers.
    pub prev_tab: Cow<'static, str>,
    /// The label of a candle's last price in a plot's legend and card.
    pub price_close: Cow<'static, str>,
    /// The label of a candle's highest price.
    pub price_high: Cow<'static, str>,
    /// The label of a candle's lowest price.
    pub price_low: Cow<'static, str>,
    /// The label of a candle's first price.
    pub price_open: Cow<'static, str>,
    /// A message that came more than once, in a toast, the status bar, or
    /// the notice log: a template, `{0}` taking the message and `{1}` how
    /// many times it came.
    pub repeated: Cow<'static, str>,
    /// A title bar's restore button (a maximized window's maximize
    /// button), for screen readers.
    pub restore: Cow<'static, str>,
    /// What the settings page's empty filter line says.
    pub settings_filter_placeholder: Cow<'static, str>,
    /// The settings page's note on a setting of names, naming the ones it
    /// may take that it does not hold: a template, `{0}` taking them.
    pub settings_names_hint: Cow<'static, str>,
    /// What the settings page shows for a switched-off toggle.
    pub settings_off: Cow<'static, str>,
    /// What the settings page shows for a switched-on toggle.
    pub settings_on: Cow<'static, str>,
    /// The button on a settings row whose value a later scope sets, which
    /// drops that value for the one before it.
    pub settings_reset: Cow<'static, str>,
    /// The settings page's note, in its first scope, on a setting a later
    /// scope sets too.
    pub settings_overridden: Cow<'static, str>,
    /// The settings page's note, in a later scope, on a setting the scope
    /// has a value of its own for.
    pub settings_own_value: Cow<'static, str>,
    /// A tab strip's button opening the menu of all its tabs, for screen
    /// readers.
    pub tab_list: Cow<'static, str>,
    /// A toolbar button's tooltip naming its command and the keys that run
    /// it: a template, `{0}` taking the command's title and `{1}` its keys.
    pub tooltip_keys: Cow<'static, str>,
    /// The heading over an action menu's commands, when it has switches too.
    pub action_menu_commands: Cow<'static, str>,
    /// The heading over an action menu's switches, when it has commands too.
    pub action_menu_switches: Cow<'static, str>,
    /// What the settings page shows for a command with no key.
    pub unbound: Cow<'static, str>,
    /// What a paged popup's footer says of the page shown: a template,
    /// `{0}` taking the page and `{1}` how many there are.
    pub page_of: Cow<'static, str>,
    /// What screen readers call a paged popup's button to the next page.
    pub next_page: Cow<'static, str>,
    /// What screen readers call a paged popup's button to the page before.
    pub previous_page: Cow<'static, str>,
    /// The days of the week as a calendar heads them, short, Monday first.
    pub weekdays: [Cow<'static, str>; 7],
}

// ========================================================================
// Strings Implementations
// ========================================================================

impl Strings {
    /// The words in English: the built-in themes' strings.
    pub const fn english() -> Self {
        Self {
            age_days: Cow::Borrowed("{0}d ago"),
            age_hours: Cow::Borrowed("{0}h ago"),
            age_minutes: Cow::Borrowed("{0}m ago"),
            age_now: Cow::Borrowed("just now"),
            breadcrumb: Cow::Borrowed("Breadcrumb"),
            cancel: Cow::Borrowed("Cancel"),
            close: Cow::Borrowed("Close"),
            command_palette: Cow::Borrowed("Commands"),
            decrease: Cow::Borrowed("Decrease"),
            find_any_case: Cow::Borrowed("Any case"),
            find_match_case: Cow::Borrowed("Match case"),
            find_smart_case: Cow::Borrowed("Smart case"),
            hints: Cow::Borrowed("Hint mode: type a label to choose, Esc cancels"),
            increase: Cow::Borrowed("Increase"),
            inspector: Cow::Borrowed("Element Inspector"),
            inspector_accessibility: Cow::Borrowed("Accessibility"),
            inspector_focus: Cow::Borrowed("Focus"),
            inspector_focusable: Cow::Borrowed("takes the keyboard"),
            inspector_focused: Cow::Borrowed("has the keyboard"),
            inspector_layout: Cow::Borrowed("Layout"),
            inspector_name: Cow::Borrowed("Name"),
            inspector_none: Cow::Borrowed("none"),
            inspector_position: Cow::Borrowed("Position"),
            inspector_role: Cow::Borrowed("Role"),
            inspector_size: Cow::Borrowed("Size"),
            key_alt: Cow::Borrowed("Alt"),
            key_conflict: Cow::Borrowed("{0} is also bound to {1}"),
            key_ctrl: Cow::Borrowed("Ctrl"),
            key_prompt: Cow::Borrowed("press a key"),
            key_shift: Cow::Borrowed("Shift"),
            key_super: Cow::Borrowed("Super"),
            list_first_row: Cow::Borrowed("first row, or the count's"),
            list_row_down: Cow::Borrowed("row down"),
            list_row_to_bottom: Cow::Borrowed("cursor row to the bottom"),
            list_row_to_middle: Cow::Borrowed("cursor row to the middle"),
            list_row_to_top: Cow::Borrowed("cursor row to the top"),
            list_row_up: Cow::Borrowed("row up"),
            load_failed: Cow::Borrowed("Could not load: {}"),
            loading: Cow::Borrowed("Loading…"),
            maximize: Cow::Borrowed("Maximize"),
            menu: Cow::Borrowed("Menu"),
            minimize: Cow::Borrowed("Minimize"),
            months: [
                Cow::Borrowed("January"),
                Cow::Borrowed("February"),
                Cow::Borrowed("March"),
                Cow::Borrowed("April"),
                Cow::Borrowed("May"),
                Cow::Borrowed("June"),
                Cow::Borrowed("July"),
                Cow::Borrowed("August"),
                Cow::Borrowed("September"),
                Cow::Borrowed("October"),
                Cow::Borrowed("November"),
                Cow::Borrowed("December"),
            ],
            month_of_year: Cow::Borrowed("{0} {1}"),
            more: Cow::Borrowed("More"),
            new_tab: Cow::Borrowed("New Tab"),
            next_tab: Cow::Borrowed("Next Tab"),
            picker_actions: Cow::Borrowed("actions"),
            picker_capped: Cow::Borrowed("(capped)"),
            picker_choose: Cow::Borrowed("Choose"),
            picker_preview: Cow::Borrowed("preview"),
            picker_save: Cow::Borrowed("save"),
            plural: PluralRule::One,
            prev_tab: Cow::Borrowed("Previous Tab"),
            price_close: Cow::Borrowed("Close"),
            price_high: Cow::Borrowed("High"),
            price_low: Cow::Borrowed("Low"),
            price_open: Cow::Borrowed("Open"),
            repeated: Cow::Borrowed("{0} ({1}x)"),
            restore: Cow::Borrowed("Restore"),
            settings_filter_placeholder: Cow::Borrowed("Filter settings"),
            settings_names_hint: Cow::Borrowed("Also takes: {0}"),
            settings_off: Cow::Borrowed("Off"),
            settings_on: Cow::Borrowed("On"),
            settings_reset: Cow::Borrowed("Reset"),
            settings_overridden: Cow::Borrowed(
                "A later scope sets this too, so this value is not in force there",
            ),
            settings_own_value: Cow::Borrowed(
                "This scope sets its own value, in force over the wider scope's",
            ),
            tab_list: Cow::Borrowed("All Tabs"),
            tooltip_keys: Cow::Borrowed("{0} ({1})"),
            action_menu_commands: Cow::Borrowed("Commands"),
            action_menu_switches: Cow::Borrowed("Switches"),
            unbound: Cow::Borrowed("unbound"),
            page_of: Cow::Borrowed("Page {0} of {1}"),
            next_page: Cow::Borrowed("Next Page"),
            previous_page: Cow::Borrowed("Previous Page"),
            weekdays: [
                Cow::Borrowed("Mo"),
                Cow::Borrowed("Tu"),
                Cow::Borrowed("We"),
                Cow::Borrowed("Th"),
                Cow::Borrowed("Fr"),
                Cow::Borrowed("Sa"),
                Cow::Borrowed("Su"),
            ],
        }
    }

    /// The string a theme file names `name` (the field's name with dashes
    /// for underscores, as in `load-failed`), to set it.
    #[cfg(feature = "kdl")]
    pub(crate) fn named_mut(&mut self, name: &str) -> Option<&mut Cow<'static, str>> {
        match name {
            "age-days" => Some(&mut self.age_days),
            "age-hours" => Some(&mut self.age_hours),
            "age-minutes" => Some(&mut self.age_minutes),
            "age-now" => Some(&mut self.age_now),
            "breadcrumb" => Some(&mut self.breadcrumb),
            "cancel" => Some(&mut self.cancel),
            "close" => Some(&mut self.close),
            "command-palette" => Some(&mut self.command_palette),
            "decrease" => Some(&mut self.decrease),
            "find-any-case" => Some(&mut self.find_any_case),
            "find-match-case" => Some(&mut self.find_match_case),
            "find-smart-case" => Some(&mut self.find_smart_case),
            "hints" => Some(&mut self.hints),
            "increase" => Some(&mut self.increase),
            "inspector" => Some(&mut self.inspector),
            "inspector-accessibility" => Some(&mut self.inspector_accessibility),
            "inspector-focus" => Some(&mut self.inspector_focus),
            "inspector-focusable" => Some(&mut self.inspector_focusable),
            "inspector-focused" => Some(&mut self.inspector_focused),
            "inspector-layout" => Some(&mut self.inspector_layout),
            "inspector-name" => Some(&mut self.inspector_name),
            "inspector-none" => Some(&mut self.inspector_none),
            "inspector-position" => Some(&mut self.inspector_position),
            "inspector-role" => Some(&mut self.inspector_role),
            "inspector-size" => Some(&mut self.inspector_size),
            "key-alt" => Some(&mut self.key_alt),
            "key-conflict" => Some(&mut self.key_conflict),
            "key-ctrl" => Some(&mut self.key_ctrl),
            "key-prompt" => Some(&mut self.key_prompt),
            "key-shift" => Some(&mut self.key_shift),
            "key-super" => Some(&mut self.key_super),
            "list-first-row" => Some(&mut self.list_first_row),
            "list-row-down" => Some(&mut self.list_row_down),
            "list-row-to-bottom" => Some(&mut self.list_row_to_bottom),
            "list-row-to-middle" => Some(&mut self.list_row_to_middle),
            "list-row-to-top" => Some(&mut self.list_row_to_top),
            "list-row-up" => Some(&mut self.list_row_up),
            "load-failed" => Some(&mut self.load_failed),
            "loading" => Some(&mut self.loading),
            "maximize" => Some(&mut self.maximize),
            "menu" => Some(&mut self.menu),
            "minimize" => Some(&mut self.minimize),
            "month-of-year" => Some(&mut self.month_of_year),
            "more" => Some(&mut self.more),
            "new-tab" => Some(&mut self.new_tab),
            "next-tab" => Some(&mut self.next_tab),
            "picker-actions" => Some(&mut self.picker_actions),
            "picker-capped" => Some(&mut self.picker_capped),
            "picker-choose" => Some(&mut self.picker_choose),
            "picker-preview" => Some(&mut self.picker_preview),
            "picker-save" => Some(&mut self.picker_save),
            "prev-tab" => Some(&mut self.prev_tab),
            "price-close" => Some(&mut self.price_close),
            "price-high" => Some(&mut self.price_high),
            "price-low" => Some(&mut self.price_low),
            "price-open" => Some(&mut self.price_open),
            "repeated" => Some(&mut self.repeated),
            "restore" => Some(&mut self.restore),
            "settings-filter-placeholder" => Some(&mut self.settings_filter_placeholder),
            "settings-names-hint" => Some(&mut self.settings_names_hint),
            "settings-off" => Some(&mut self.settings_off),
            "settings-on" => Some(&mut self.settings_on),
            "settings-reset" => Some(&mut self.settings_reset),
            "settings-overridden" => Some(&mut self.settings_overridden),
            "settings-own-value" => Some(&mut self.settings_own_value),
            "tab-list" => Some(&mut self.tab_list),
            "tooltip-keys" => Some(&mut self.tooltip_keys),
            "action-menu-commands" => Some(&mut self.action_menu_commands),
            "action-menu-switches" => Some(&mut self.action_menu_switches),
            "unbound" => Some(&mut self.unbound),
            "page-of" => Some(&mut self.page_of),
            "next-page" => Some(&mut self.next_page),
            "previous-page" => Some(&mut self.previous_page),
            _ => {
                // `month-1` is January, `weekday-1` Monday.
                let (names, number) = match name.strip_prefix(MONTH) {
                    Some(number) => (&mut self.months[..], number),
                    None => (&mut self.weekdays[..], name.strip_prefix(WEEKDAY)?),
                };
                names.get_mut(number.parse::<usize>().ok()?.checked_sub(1)?)
            }
        }
    }

    /// `template` with `values` set in: `{}` takes the next value in turn,
    /// and `{0}`, `{1}`, ... the value at that index, so a translation may
    /// order them as its language does. A place with forms of a word,
    /// `{0|day|days}`, takes the one that goes beside that value by
    /// [`Strings::plural`], the last when it gives fewer. A place naming no
    /// value is left as written, and a value no place names is not shown.
    ///
    /// ```
    /// use misty::Strings;
    ///
    /// let words = Strings::english();
    /// assert_eq!(words.fill("{0} {0|file|files}", &["1"]), "1 file");
    /// assert_eq!(words.fill("{0} {0|file|files}", &["12"]), "12 files");
    /// ```
    pub fn fill(&self, template: &str, values: &[&str]) -> String {
        let mut text = String::new();
        let mut next = 0;
        let mut rest = template;
        while let Some(open) = rest.find(PLACE_OPEN) {
            text.push_str(&rest[..open]);
            let after = &rest[open + PLACE_OPEN.len_utf8()..];
            let Some(close) = after.find(PLACE_CLOSE) else {
                rest = &rest[open..];
                break;
            };
            let mut forms = after[..close].split(FORM_BREAK);
            let index = match forms.next().unwrap_or_default() {
                "" => {
                    next += 1;
                    Some(next - 1)
                }
                number => number.parse::<usize>().ok(),
            };
            let forms: Vec<&str> = forms.collect();
            match index.and_then(|index| values.get(index)) {
                Some(value) => text.push_str(self.form_beside(value, &forms).unwrap_or(value)),
                None => text.push_str(&rest[open..open + PLACE_OPEN.len_utf8() + close + 1]),
            }
            rest = &after[close + PLACE_CLOSE.len_utf8()..];
        }
        text.push_str(rest);
        text
    }

    /// Which of `forms` goes beside `count`, or `None` without any.
    fn form_beside<'a>(&self, count: &str, forms: &[&'a str]) -> Option<&'a str> {
        // What is no whole number takes the form of the most.
        let form = count
            .parse()
            .map_or(usize::MAX, |count| self.plural.form(count));
        forms.get(form.min(forms.len().checked_sub(1)?)).copied()
    }
}

impl Default for Strings {
    fn default() -> Self {
        Self::english()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `text`, a message that came `repeats` times, as `strings` write it:
/// unchanged when it came once, else through [`Strings::repeated`].
pub(crate) fn repeated(strings: &Strings, text: &str, repeats: usize) -> String {
    match repeats {
        1 => text.to_owned(),
        repeats => strings.fill(&strings.repeated, &[text, &repeats.to_string()]),
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_template_takes_its_value_wherever_it_says_so() {
        let english = Strings::english();
        assert_eq!(
            english.fill(&english.load_failed, &["permission denied"]),
            "Could not load: permission denied"
        );
        assert_eq!(
            english.fill("{} konnte nicht laden", &["x"]),
            "x konnte nicht laden"
        );
        assert_eq!(
            english.fill(&english.key_conflict, &["Ctrl+S", "Save"]),
            "Ctrl+S is also bound to Save"
        );
        assert_eq!(
            english.fill("{1} nutzt schon {0}", &["Ctrl+S", "Save"]),
            "Save nutzt schon Ctrl+S",
            "numbered places in another order"
        );
        assert_eq!(english.fill("{} and {}", &["a", "b"]), "a and b", "in turn");
        assert_eq!(
            english.fill("{} {2} {x} {", &["a"]),
            "a {2} {x} {",
            "places naming no value stay as written"
        );
    }

    #[test]
    fn test_a_word_takes_the_form_of_its_count() {
        let polish = Strings {
            plural: PluralRule::Polish,
            ..Strings::english()
        };
        let age = "{0} {0|dzień|dni|dni} temu";
        assert_eq!(polish.fill(age, &["1"]), "1 dzień temu");
        let files = "{0|plik|pliki|plików}";
        assert_eq!(polish.fill(files, &["22"]), "pliki");
        assert_eq!(polish.fill(files, &["5"]), "plików");
        assert_eq!(polish.fill("{0|a|b}", &["5"]), "b", "fewer than there are");
        assert_eq!(polish.fill("{0|a|b}", &["1.5"]), "b", "not whole");
        assert_eq!(polish.fill("{3|a|b}", &["1"]), "{3|a|b}", "no such value");
    }

    #[test]
    fn test_a_message_is_counted_only_when_it_came_again() {
        let english = Strings::english();
        assert_eq!(repeated(&english, "Saved", 1), "Saved");
        assert_eq!(repeated(&english, "Saved", 3), "Saved (3x)");
    }

    #[cfg(feature = "kdl")]
    #[test]
    fn test_every_field_has_a_theme_file_name() {
        let mut strings = Strings::english();
        let names = [
            "age-days",
            "age-hours",
            "age-minutes",
            "age-now",
            "breadcrumb",
            "cancel",
            "close",
            "command-palette",
            "decrease",
            "find-any-case",
            "find-match-case",
            "find-smart-case",
            "hints",
            "increase",
            "inspector",
            "inspector-accessibility",
            "inspector-focus",
            "inspector-focusable",
            "inspector-focused",
            "inspector-layout",
            "inspector-name",
            "inspector-none",
            "inspector-position",
            "inspector-role",
            "inspector-size",
            "key-alt",
            "key-conflict",
            "key-ctrl",
            "key-prompt",
            "key-shift",
            "key-super",
            "list-first-row",
            "list-row-down",
            "list-row-to-bottom",
            "list-row-to-middle",
            "list-row-to-top",
            "list-row-up",
            "load-failed",
            "loading",
            "maximize",
            "menu",
            "minimize",
            "more",
            "new-tab",
            "next-tab",
            "picker-actions",
            "picker-capped",
            "picker-choose",
            "picker-preview",
            "picker-save",
            "prev-tab",
            "price-close",
            "price-high",
            "price-low",
            "price-open",
            "repeated",
            "restore",
            "settings-filter-placeholder",
            "settings-names-hint",
            "settings-off",
            "settings-on",
            "settings-overridden",
            "settings-own-value",
            "settings-reset",
            "tab-list",
            "tooltip-keys",
            "action-menu-commands",
            "action-menu-switches",
            "unbound",
            "page-of",
            "next-page",
            "previous-page",
            "month-of-year",
            "month-12",
            "weekday-1",
        ];
        for name in names {
            *strings.named_mut(name).expect(name) = Cow::Borrowed("x");
        }
        for name in ["nope", "month-0", "month-13", "weekday-8", "weekday-x"] {
            assert!(strings.named_mut(name).is_none(), "{name}");
        }
        let mut months = Strings::english().months;
        months[11] = "x".into();
        let mut weekdays = Strings::english().weekdays;
        weekdays[0] = "x".into();
        let all_set = Strings {
            month_of_year: "x".into(),
            months,
            plural: PluralRule::One,
            weekdays,
            age_days: "x".into(),
            age_hours: "x".into(),
            age_minutes: "x".into(),
            age_now: "x".into(),
            breadcrumb: "x".into(),
            cancel: "x".into(),
            close: "x".into(),
            command_palette: "x".into(),
            decrease: "x".into(),
            find_any_case: "x".into(),
            find_match_case: "x".into(),
            find_smart_case: "x".into(),
            hints: "x".into(),
            increase: "x".into(),
            inspector: "x".into(),
            inspector_accessibility: "x".into(),
            inspector_focus: "x".into(),
            inspector_focusable: "x".into(),
            inspector_focused: "x".into(),
            inspector_layout: "x".into(),
            inspector_name: "x".into(),
            inspector_none: "x".into(),
            inspector_position: "x".into(),
            inspector_role: "x".into(),
            inspector_size: "x".into(),
            key_alt: "x".into(),
            key_conflict: "x".into(),
            key_ctrl: "x".into(),
            key_prompt: "x".into(),
            key_shift: "x".into(),
            key_super: "x".into(),
            list_first_row: "x".into(),
            list_row_down: "x".into(),
            list_row_to_bottom: "x".into(),
            list_row_to_middle: "x".into(),
            list_row_to_top: "x".into(),
            list_row_up: "x".into(),
            load_failed: "x".into(),
            loading: "x".into(),
            maximize: "x".into(),
            menu: "x".into(),
            minimize: "x".into(),
            more: "x".into(),
            new_tab: "x".into(),
            next_tab: "x".into(),
            picker_actions: "x".into(),
            picker_capped: "x".into(),
            picker_choose: "x".into(),
            picker_preview: "x".into(),
            picker_save: "x".into(),
            prev_tab: "x".into(),
            price_close: "x".into(),
            price_high: "x".into(),
            price_low: "x".into(),
            price_open: "x".into(),
            repeated: "x".into(),
            restore: "x".into(),
            settings_filter_placeholder: "x".into(),
            settings_names_hint: "x".into(),
            settings_off: "x".into(),
            settings_on: "x".into(),
            settings_reset: "x".into(),
            settings_overridden: "x".into(),
            settings_own_value: "x".into(),
            tab_list: "x".into(),
            tooltip_keys: "x".into(),
            action_menu_commands: "x".into(),
            action_menu_switches: "x".into(),
            unbound: "x".into(),
            page_of: "x".into(),
            next_page: "x".into(),
            previous_page: "x".into(),
        };
        assert_eq!(strings, all_set, "each name sets its own field");
    }
}
