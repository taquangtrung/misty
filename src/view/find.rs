//! [`find_card`]: the card a search is typed on, over the element being
//! searched, as a layer over the
//! [`FindCard`](crate::widgets::FindCard) widget.

use std::borrow::Cow;
use std::rc::Rc;
use std::time::Instant;

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::cursor::CursorIcon;
use super::super::base::geometry::{Point, Rect};
use super::super::base::theme::Theme;
use super::super::input::event::Input;
use super::super::widgets::find::FindCase;
use super::super::widgets::find_card::{self, FindCardResponse};
use super::controls::{Callback, call};
use super::element::{Element, Kind, Overlay, overlay};
use super::node::{Call, Drawn, Spec};

// ========================================================================
// Constants
// ========================================================================

/// What names a search the app does not.
const DEFAULT_LABEL: &str = "/";

// ========================================================================
// Data Structures
// ========================================================================

/// The card a search is typed on, as a layer over the element being
/// searched. Made by [`find_card`].
pub struct FindCard<'a, A> {
    /// How the case of letters counts, or `None` where misty keeps it.
    case: Option<FindCase>,
    /// Whether it has the case button.
    case_button: bool,
    /// How many matches the search found, in the app's words.
    count: Cow<'a, str>,
    /// The queries to recall, the latest first, or `None` where misty keeps
    /// them.
    history: Option<&'a [String]>,
    /// The id the app gives the keyboard by, if any.
    id: Option<Cow<'a, str>>,
    /// What names the search.
    label: &'a str,
    /// What giving the search up runs.
    on_cancel: Option<Callback<A, ()>>,
    /// What changing the case runs.
    on_case: Option<Callback<A, FindCase>>,
    /// What editing the query runs.
    on_change: Option<Callback<A, String>>,
    /// What the card starting to rest, or to be typed on again, runs.
    on_rest: Option<Callback<A, bool>>,
    /// What ending the typing runs.
    on_submit: Option<Callback<A, ()>>,
    /// What is searched for.
    query: &'a str,
    /// Whether the card rests, or `None` where misty keeps it.
    resting: Option<bool>,
}

/// The widget of a [`find_card`].
pub(crate) struct FindBox {
    card: find_card::FindCard,
}

/// What the app's state says a [`find_card`] shows.
pub(crate) struct FindProps<'a> {
    case: Option<FindCase>,
    case_button: bool,
    count: &'a str,
    history: Option<&'a [String]>,
    label: &'a str,
    query: &'a str,
    resting: Option<bool>,
}

/// What the user did on a [`find_card`].
pub(crate) enum FindChange {
    Cancelled,
    Case(FindCase),
    Query(String),
    Resumed,
    Submitted,
}

// ========================================================================
// FindBox Implementations
// ========================================================================

impl Widget for FindBox {
    type Output = ();
    type Response = FindCardResponse;

    fn cursor_at(&self, point: Point) -> Option<CursorIcon> {
        self.card.cursor_at(point)
    }

    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> FindCardResponse {
        self.card.handle(input, cx)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        self.card.draw(frame, area, theme);
    }

    fn set_focused(&mut self, focused: bool) {
        self.card.set_focused(focused);
    }

    fn is_focused(&self) -> bool {
        self.card.is_focused()
    }

    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        self.card.about_to_wait(cx)
    }
}

impl Control for FindBox {
    type Props<'a> = FindProps<'a>;
    type Value = FindChange;

    fn sync(&mut self, props: FindProps<'_>) {
        self.card.follow(props.query, props.resting);
        self.card.set_label(props.label);
        self.card
            .set_count(Some(props.count).filter(|count| !count.is_empty()));
        self.card.set_case_button(props.case_button);
        if let Some(case) = props.case {
            self.card.set_case(case);
        }
        if let Some(history) = props.history
            && self.card.history() != history
        {
            self.card.set_history(history);
        }
    }

    /// The layer it is in decides, whatever it measures.
    fn measure(&self, _width: f32, _cx: &MeasureCx) -> f32 {
        0.0
    }

    fn changed(&self, response: FindCardResponse) -> Option<FindChange> {
        match response {
            FindCardResponse::Cancelled => Some(FindChange::Cancelled),
            FindCardResponse::CaseChanged(case) => Some(FindChange::Case(case)),
            FindCardResponse::Changed => Some(FindChange::Query(self.card.query().to_owned())),
            FindCardResponse::Handled | FindCardResponse::Ignored => None,
            FindCardResponse::Resumed => Some(FindChange::Resumed),
            FindCardResponse::Submitted => Some(FindChange::Submitted),
        }
    }
}

// ========================================================================
// FindCard Implementations
// ========================================================================

impl<'a, A> FindCard<'a, A> {
    /// Known by the id `name`, for [`AppCx::focus`](crate::AppCx::focus) to
    /// give the card the keyboard as the search starts.
    pub fn id(self, name: impl Into<Cow<'a, str>>) -> Self {
        Self {
            id: Some(name.into()),
            ..self
        }
    }

    /// Names the search `label` rather than `/`: `?` for one that goes
    /// back, or a word.
    pub fn label(self, label: &'a str) -> Self {
        Self { label, ..self }
    }

    /// Shows `count` at the query's right: how many matches the app found,
    /// in its words (`3 of 12`).
    pub fn count(self, count: impl Into<Cow<'a, str>>) -> Self {
        Self {
            count: count.into(),
            ..self
        }
    }

    /// Has the case of letters count as the app's state says, changed
    /// through [`FindCard::on_case`]. Without it misty keeps the case while
    /// the card shows, smart at first.
    pub fn case(self, case: FindCase) -> Self {
        Self {
            case: Some(case),
            ..self
        }
    }

    /// Whether the card has its case button, as it does without this:
    /// `false` for a search the case is no choice in, as
    /// [`widgets::FindCard::set_case_button`](crate::widgets::FindCard::set_case_button)
    /// says.
    pub fn case_button(self, shows: bool) -> Self {
        Self {
            case_button: shows,
            ..self
        }
    }

    /// The queries Up and Down recall, the latest first, for an app that
    /// adds each one submitted. Without it misty keeps them while the card
    /// shows.
    pub fn history(self, history: &'a [String]) -> Self {
        Self {
            history: Some(history),
            ..self
        }
    }

    /// Has the card rest (`true`), showing the search and taking no keys, or
    /// be typed on, as the app's state says, changed through
    /// [`FindCard::on_rest`]: for an app with a command that types on.
    /// Without it misty keeps it: typed on until Enter, and again once the
    /// query is pressed.
    pub fn resting(self, resting: bool) -> Self {
        Self {
            resting: Some(resting),
            ..self
        }
    }

    /// What runs on the app's state when Enter has the card rest (`true`),
    /// and when a press on the query has it typed on again.
    pub fn on_rest(self, apply: impl Fn(&mut A, bool) + 'static) -> Self {
        Self {
            on_rest: Some(Rc::new(apply)),
            ..self
        }
    }

    /// What runs on the app's state with the query when the user edits or
    /// recalls one: store it, and search for it.
    pub fn on_change(self, apply: impl Fn(&mut A, String) + 'static) -> Self {
        Self {
            on_change: Some(Rc::new(apply)),
            ..self
        }
    }

    /// What runs on the app's state when the user changes how the case of
    /// letters counts: store it, and search again.
    pub fn on_case(self, apply: impl Fn(&mut A, FindCase) + 'static) -> Self {
        Self {
            on_case: Some(Rc::new(apply)),
            ..self
        }
    }

    /// What runs on the app's state on Enter, which ends the typing: stop
    /// showing the card, or leave it up, resting, while the app's keys step
    /// through the matches. Keys a resting card has go to
    /// [`App::key`](crate::App::key).
    pub fn on_submit(self, apply: impl Fn(&mut A) + 'static) -> Self {
        Self {
            on_submit: Some(Rc::new(move |app: &mut A, ()| apply(app))),
            ..self
        }
    }

    /// What runs on the app's state on Esc, which gives the search up: stop
    /// showing the card, and the matches.
    pub fn on_cancel(self, apply: impl Fn(&mut A) + 'static) -> Self {
        Self {
            on_cancel: Some(Rc::new(move |app: &mut A, ()| apply(app))),
            ..self
        }
    }
}

impl<A: 'static> Spec<A> for FindCard<'_, A> {
    type Widget = FindBox;

    const KIND: &'static str = "find_card";

    fn create(&self) -> FindBox {
        let mut card = find_card::FindCard::new(self.label);
        card.open_with(self.query);
        FindBox { card }
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) -> FindProps<'b> {
        FindProps {
            case: self.case,
            case_button: self.case_button,
            count: &self.count,
            history: self.history,
            label: self.label,
            query: self.query,
            resting: self.resting,
        }
    }

    fn call(&self, change: FindChange) -> Option<Call<A>> {
        match change {
            FindChange::Cancelled => call(self.on_cancel.as_ref(), ()),
            FindChange::Case(case) => call(self.on_case.as_ref(), case),
            FindChange::Query(query) => call(self.on_change.as_ref(), query),
            FindChange::Resumed => call(self.on_rest.as_ref(), false),
            FindChange::Submitted => {
                let rest = call(self.on_rest.as_ref(), true);
                let submit = call(self.on_submit.as_ref(), ());
                Some(Box::new(move |app: &mut A| {
                    rest.into_iter().chain(submit).for_each(|run| run(app));
                }))
            }
        }
    }

    /// Draws the card in the corner of `rect`, the element it lies over,
    /// taking the pointer over the card alone.
    fn draw(&self, widget: &mut FindBox, frame: &mut Frame, rect: Rect, theme: &Theme) -> Drawn {
        widget.draw(frame, rect, theme);
        widget.card.rect().unwrap_or(rect).into()
    }

    fn describe(&self, widget: &FindBox, frame: &mut Frame, id: FocusId) {
        widget.card.access(frame, id);
    }

    fn tips(&self, widget: &FindBox) -> Vec<(Rect, String)> {
        widget.card.case_tip().into_iter().collect()
    }

    fn act(
        &self,
        widget: &mut FindBox,
        id: FocusId,
        action: AccessAction,
    ) -> Option<FindCardResponse> {
        Some(widget.card.access_action(id, action))
    }

    fn caret(&self, widget: &FindBox) -> Option<Rect> {
        widget.card.cursor_area()
    }

    /// Its query and its button show the keyboard themselves.
    fn draws_focus_ring(&self) -> bool {
        false
    }

    fn grows(&self) -> bool {
        true
    }
}

impl<'a, A: 'static> From<FindCard<'a, A>> for Overlay<'a, A> {
    /// Over the element it is given to, which keeps the keys and the
    /// pointer the card leaves.
    fn from(card: FindCard<'a, A>) -> Self {
        let id = card.id.clone();
        let element = Element::new(Kind::Control(Box::new(card)));
        overlay(match id {
            Some(id) => element.id(id),
            None => element,
        })
        .over_element()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The card a search for `query` is typed on, in the top right corner of
/// the element it is given to with
/// [`Element::overlay_option`](crate::Element::overlay_option), for as long
/// as the app searches. It takes the keys, and shows what
/// [`widgets::FindCard`](crate::widgets::FindCard) does.
///
/// The app finds the matches, with
/// [`find_matches`](crate::widgets::find_matches) for its own rows, and
/// lights them with
/// [`highlight_matches`](crate::widgets::highlight_matches).
///
/// ```
/// use misty::view::{column, find_card, text};
/// use misty::{App, Element, Theme, WindowId};
///
/// struct Notes {
///     body: String,
///     search: Option<String>,
///     theme: Theme,
/// }
///
/// impl App for Notes {
///     fn view(&self, _window: WindowId) -> Element<'_, Self> {
///         let search = self.search.as_ref().map(|query| {
///             find_card(query)
///                 .on_change(|app: &mut Self, query| app.search = Some(query))
///                 .on_cancel(|app: &mut Self| app.search = None)
///         });
///         column([text(self.body.as_str()).into()]).overlay_option(search)
///     }
///
///     fn theme(&self) -> &Theme {
///         &self.theme
///     }
/// }
/// ```
pub fn find_card<'a, A>(query: &'a str) -> FindCard<'a, A> {
    FindCard {
        case: None,
        case_button: true,
        count: Cow::Borrowed(""),
        history: None,
        id: None,
        label: DEFAULT_LABEL,
        on_cancel: None,
        on_case: None,
        on_change: None,
        on_rest: None,
        on_submit: None,
        query,
        resting: None,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(all(test, feature = "testing"))]
mod tests {
    use accesskit::Role;

    use super::*;
    use crate::input::event::PointerButton;
    use crate::testing::TreeWindow;
    use crate::view::{button, column};
    use crate::{App, AppCx, Key, KeyCode, Mods, WindowId};

    /// A window searched from its `/` key.
    #[derive(Default)]
    struct Searched {
        cancelled: bool,
        case: Option<FindCase>,
        keys: Vec<String>,
        pressed: bool,
        query: String,
        rests: Vec<bool>,
        shown: bool,
        submitted: Vec<String>,
        theme: Theme,
    }

    impl App for Searched {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let card = find_card(&self.query)
                .id("find")
                .count("1 of 2")
                .on_change(|app: &mut Self, query| app.query = query)
                .on_case(|app, case| app.case = Some(case))
                .on_rest(|app, resting| app.rests.push(resting))
                .on_submit(|app| app.submitted.push(app.query.clone()))
                .on_cancel(|app| {
                    app.cancelled = true;
                    app.shown = false;
                });
            column([button("Under")
                .on_click(|app: &mut Self| app.pressed = true)
                .into()])
            .grow(1.0)
            .overlay_option(self.shown.then_some(card))
        }

        fn key(&mut self, key: Key, cx: &mut AppCx<'_>) -> bool {
            self.keys.push(key.to_string());
            if key == Key::new(KeyCode::Char('/'), Mods::NONE) {
                self.shown = true;
                cx.focus("find");
            }
            true
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// A window with the card open and the keyboard on it.
    fn window() -> TreeWindow<Searched> {
        let app = Searched {
            theme: Theme::dark(),
            ..Searched::default()
        };
        let mut window = TreeWindow::new(app, "find", 600, 400);
        window.press("/");
        window
    }

    #[test]
    fn test_typing_reaches_the_app_and_enter_leaves_the_keys_to_it() {
        let mut window = window();
        window.type_text("ab");
        assert_eq!(window.app().query, "ab");
        window.press("RET");
        assert_eq!(window.app().submitted, ["ab"]);
        window.press("n");
        assert_eq!(window.app().query, "ab", "the card rests");
        assert_eq!(window.app().keys, ["/", "n"], "and the app steps");
        window.click(Role::SearchInput, "/");
        window.type_text("c");
        assert_eq!(window.app().query, "abc", "pressed, it is typed on");
        assert_eq!(window.app().rests, [true, false]);
        window.press("ESC");
        assert!(window.app().cancelled);
        assert!(!window.ui_text().contains("SearchInput"));
    }

    #[test]
    fn test_what_the_card_does_not_cover_still_takes_the_pointer() {
        let mut window = window();
        window.click(Role::Button, "Under");
        assert!(window.app().pressed);
        let card = window.center(Role::SearchInput, "/");
        assert!(card.x > 300.0 && card.y < 60.0, "{card:?}: the corner");
        window.click(Role::Button, "Smart case");
        assert_eq!(window.app().case, Some(FindCase::Sensitive));
        window.click_at(card, PointerButton::Left);
        window.type_text("a");
        assert_eq!(window.app().query, "a");
    }

    #[test]
    fn test_with_no_callbacks_the_card_keeps_its_case_and_history() {
        struct Bare(Theme, bool);

        impl App for Bare {
            fn view(&self, _window: WindowId) -> Element<'_, Self> {
                column([])
                    .grow(1.0)
                    .overlay(find_card("needle").case_button(self.1))
            }

            fn theme(&self) -> &Theme {
                &self.0
            }
        }

        let mut window = TreeWindow::new(Bare(Theme::dark(), true), "bare", 600, 400);
        window.click(Role::Button, "Smart case");
        assert!(window.ui_text().contains("Match case"));
        window.click(Role::SearchInput, "/");
        for keys in ["RET", "ESC", "<up>", "a", "TAB"] {
            window.press(keys);
            assert!(window.ui_text().contains("needle"), "{keys}");
        }
        let window = TreeWindow::new(Bare(Theme::dark(), false), "plain", 600, 400);
        let heard = window.ui_text();
        assert!(
            heard.contains("needle") && !heard.contains("Smart case"),
            "{heard}"
        );
    }
}
