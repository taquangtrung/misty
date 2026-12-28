//! [`plot`]: series of values over a shared run of points (prices over
//! days, readings over time) in stacked panes, each with its own value
//! axis and legend, and a crosshair the pointer and the keyboard move,
//! dotting each line where it crosses, with a card reading the point's
//! values beside it when asked ([`Plot::point_card`]).
//! Drag or the arrows pan, the wheel or `+` and `-` zoom, and the app keeps
//! the [`PlotView`] that says what is shown.

pub(crate) mod draw;
pub(crate) mod geometry;
pub(crate) mod model;

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, Node as AccessNode, Role};

use self::draw::{PlotLayout, draw_plot};
use self::model::{Mark, Pane, PlotView};
use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::mirror::Flip;
use super::super::app::widget::{Response, Widget};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::theme::Theme;
use super::super::input::event::{Input, PointerButton, WheelDelta, WheelInput};
use super::super::render::any_icon::AnyIcon;
use super::controls::Callback;
use super::element::{Element, Kind};
use super::node::{Call, Drawn, Spec};

// ========================================================================
// Constants
// ========================================================================

/// How much one wheel notch or one `+` zooms in: the share of the points
/// still shown.
const ZOOM_IN: f32 = 0.8;

/// How much one wheel notch or one `-` zooms out.
const ZOOM_OUT: f32 = 1.25;

/// What screen readers hear between a point's label and what happened.
const SUMMARY_SEPARATOR: &str = ", ";

// ========================================================================
// Data Structures
// ========================================================================

/// A plot of series over shared points in stacked panes, as an element.
/// Made by [`plot`].
pub struct Plot<'a, A> {
    /// How many points the series run over.
    pub(crate) count: usize,
    /// The icon before a point's label on the point card.
    pub(crate) label_icon: Option<AnyIcon>,
    /// What the bottom labels a point with, or `None` for its index.
    pub(crate) labels: Option<Box<dyn Fn(usize) -> String + 'a>>,
    /// What happened at points of it, in any order.
    pub(crate) marks: Vec<Mark<'a>>,
    /// The name screen readers call it by.
    pub(crate) name: Option<&'a str>,
    /// What runs on the app's state with the view the user moved to, or
    /// `None` for a plot that only shows.
    pub(crate) on_change: Option<Callback<A, PlotView>>,
    /// The panes, top to bottom.
    pub(crate) panes: Vec<Pane<'a>>,
    /// Whether a card beside the crosshair reads the point's values.
    pub(crate) point_card: bool,
    /// What part of the points is shown, and where the crosshair is.
    pub(crate) view: PlotView,
}

/// What the store keeps for a plot between frames.
pub(crate) struct PlotBox<A> {
    /// The press a drag pans from, while the left button is held.
    drag: Option<Drag>,
    /// What turns the window around for the plot in one laid out from right
    /// to left.
    flip: Flip,
    /// Whether it has the keyboard.
    focused: bool,
    /// Where it was drawn last, if it had points to show.
    layout: Option<PlotLayout>,
    /// The call the last input it took makes, until the store takes it.
    pending: Cell<Option<Call<A>>>,
    /// Where the pointer is over the data, which the point card follows;
    /// `None` while it is elsewhere, or the keyboard moved the crosshair.
    pointer: Option<Point>,
    /// Where it was drawn last.
    rect: Rect,
}

/// Where a drag started and the view it pans from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    /// The view at the press.
    view: PlotView,
    /// Where across the window the press was.
    x: f32,
}

/// Whether a plot used an input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Handled(bool);

// ========================================================================
// Handled Implementations
// ========================================================================

impl Response for Handled {
    fn is_ignored(&self) -> bool {
        !self.0
    }
}

// ========================================================================
// Plot Implementations
// ========================================================================

impl<'a, A> Plot<'a, A> {
    /// This plot with `pane` below the panes added before it.
    pub fn pane(mut self, pane: Pane<'a>) -> Self {
        self.panes.push(pane);
        self
    }

    /// This plot labeling point `index` along the bottom, and on the
    /// crosshair, with what `label` says (a date).
    pub fn labels(mut self, label: impl Fn(usize) -> String + 'a) -> Self {
        self.labels = Some(Box::new(label));
        self
    }

    /// This plot panned, zoomed, and pointed at by the user, `apply`
    /// running on the app's state with each new view: by dragging, the
    /// wheel, and the pointer over it, and with the keyboard (`h` and
    /// `l` or the arrows move the crosshair, `+` and `-` zoom, `0` goes
    /// back to the newest points, Esc drops the crosshair).
    pub fn on_change(mut self, apply: impl Fn(&mut A, PlotView) + 'static) -> Self {
        self.on_change = Some(Rc::new(apply));
        self
    }

    /// This plot marking what happened at its points: each of `marks` an
    /// icon under its point in the first pane, those too close to the one
    /// before left out until zoomed in to, and its words on the point card.
    pub fn marks(mut self, marks: impl IntoIterator<Item = Mark<'a>>) -> Self {
        self.marks.extend(marks);
        self
    }

    /// This plot with `icon` before the point's label on
    /// the point card.
    pub fn label_icon(mut self, icon: impl Into<AnyIcon>) -> Self {
        self.label_icon = Some(icon.into());
        self
    }

    /// This plot showing a card beside the crosshair: the point's label,
    /// then each named series and what it reads there, on a raised box
    /// that keeps to the data's side away from the plot's edge. The legend
    /// reads the same values along each pane's top; the card puts them
    /// where the eye already is.
    pub fn point_card(mut self) -> Self {
        self.point_card = true;
        self
    }

    /// The name screen readers call this plot by.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// What the bottom labels point `index` with.
    pub(crate) fn label_of(&self, index: usize) -> String {
        match &self.labels {
            Some(label) => label(index),
            None => index.to_string(),
        }
    }

    /// The view `input` moves to, given where the plot was drawn, or
    /// `None` when the input is not the plot's.
    fn view_after(&self, widget: &mut PlotBox<A>, input: &Input) -> Option<PlotView> {
        let layout = widget.layout?;
        match input {
            Input::Key(key) if widget.focused => self.view_after_key(*key, &layout),
            Input::PointerButton(button) if button.button == PointerButton::Left => {
                let is_inside = layout.data.contains(button.position);
                widget.drag = (button.pressed && is_inside).then_some(Drag {
                    view: self.view,
                    x: button.position.x,
                });
                is_inside.then_some(self.view)
            }
            Input::PointerMoved(point) => Some(self.view_after_move(widget.drag, &layout, *point)),
            Input::PointerLeft if widget.drag.is_none() => Some(self.view.with_cursor(None)),
            Input::Wheel(wheel) if layout.data.contains(wheel.position) => {
                Some(self.view_after_wheel(&layout, wheel))
            }
            _ => None,
        }
    }

    /// The view the pointer at `point` leaves: panned by a drag, else
    /// with the crosshair on the point under it.
    fn view_after_move(&self, drag: Option<Drag>, layout: &PlotLayout, point: Point) -> PlotView {
        match drag {
            Some(drag) if layout.x.slot > 0.0 => {
                let by = ((drag.x - point.x) / layout.x.slot).round() as isize;
                drag.view.panned(by, self.count).with_cursor(None)
            }
            Some(_) | None => {
                let under = layout
                    .data
                    .contains(point)
                    .then(|| layout.x.index_at(point.x))
                    .flatten();
                self.view.with_cursor(under)
            }
        }
    }

    /// The view a turn of the wheel zooms to, around the point under it.
    fn view_after_wheel(&self, layout: &PlotLayout, wheel: &WheelInput) -> PlotView {
        let up = match wheel.delta {
            WheelDelta::Lines(delta) | WheelDelta::Pixels(delta) => delta.y,
        };
        let factor = match up > 0.0 {
            true => ZOOM_IN,
            false => ZOOM_OUT,
        };
        let anchor = layout
            .x
            .index_at(wheel.position.x)
            .unwrap_or(layout.x.first + layout.x.len.saturating_sub(1));
        self.view.zoomed(factor, anchor, self.count)
    }

    /// The view `key` moves to while the plot has the keyboard.
    fn view_after_key(&self, key: Key, layout: &PlotLayout) -> Option<PlotView> {
        if key.mods != Mods::NONE && key.mods != Mods::SHIFT {
            return None;
        }
        let anchor = self
            .view
            .cursor
            .unwrap_or(layout.x.first + layout.x.len.saturating_sub(1));
        match key.code {
            KeyCode::Left | KeyCode::Char('h') => Some(self.view.stepped(-1, self.count)),
            KeyCode::Right | KeyCode::Char('l') => Some(self.view.stepped(1, self.count)),
            KeyCode::Char('+' | '=') => Some(self.view.zoomed(ZOOM_IN, anchor, self.count)),
            KeyCode::Char('-') => Some(self.view.zoomed(ZOOM_OUT, anchor, self.count)),
            KeyCode::Char('0') => Some(self.view.reset()),
            KeyCode::Esc => self.view.cursor.map(|_| self.view.with_cursor(None)),
            _ => None,
        }
    }

    /// What screen readers say of the point under the crosshair.
    fn summary(&self) -> Option<String> {
        let cursor = self.view.cursor?;
        let mut summary = self.label_of(cursor);
        for mark in self.marks.iter().filter(|mark| mark.point == cursor) {
            summary.push_str(SUMMARY_SEPARATOR);
            summary.push_str(mark.text);
        }
        Some(summary)
    }
}

impl<A: 'static> Spec<A> for Plot<'_, A> {
    type Widget = PlotBox<A>;

    const KIND: &'static str = "plot";

    fn create(&self) -> PlotBox<A> {
        PlotBox {
            drag: None,
            flip: Flip::default(),
            focused: false,
            layout: None,
            pending: Cell::new(None),
            pointer: None,
            rect: Rect::default(),
        }
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) {}

    fn call(&self, value: Call<A>) -> Option<Call<A>> {
        Some(value)
    }

    fn draw(&self, widget: &mut PlotBox<A>, frame: &mut Frame, rect: Rect, theme: &Theme) -> Drawn {
        widget.rect = rect;
        widget.flip = Flip::unturned(frame, rect);
        let mut layout = None;
        let pointer = widget.pointer;
        widget.flip.drawn(frame, |frame| {
            frame.clipped(rect, |frame| {
                layout = draw_plot(self, frame, rect, theme, pointer);
            });
        });
        widget.layout = layout;
        rect.into()
    }

    fn describe(&self, widget: &PlotBox<A>, frame: &mut Frame, id: FocusId) {
        let mut node = AccessNode::new(Role::Figure);
        if let Some(name) = self.name {
            node.set_label(name);
        }
        if let Some(summary) = self.summary() {
            node.set_value(summary);
        }
        node.add_action(Action::Focus);
        frame.access(id, widget.rect, node);
    }

    fn act(
        &self,
        _widget: &mut PlotBox<A>,
        _id: FocusId,
        _action: AccessAction,
    ) -> Option<Handled> {
        None
    }

    fn handle(&self, widget: &mut PlotBox<A>, input: &Input, cx: &mut EventCx<'_>) -> Handled {
        let Some(apply) = &self.on_change else {
            return Handled(false);
        };
        let input = &*widget.flip.input(input);
        let pointer = widget.pointer_after(input);
        if pointer != widget.pointer {
            widget.pointer = pointer;
            // The card follows the pointer within a point, where the view
            // stays as it is.
            if self.point_card {
                cx.request_redraw();
            }
        }
        let Some(view) = self.view_after(widget, input) else {
            return Handled(false);
        };
        if view != self.view {
            let apply = Rc::clone(apply);
            widget
                .pending
                .set(Some(Box::new(move |app: &mut A| apply(app, view))));
        }
        Handled(true)
    }

    /// Its points go on to the right in every language.
    fn is_left_to_right(&self) -> bool {
        true
    }

    fn grows(&self) -> bool {
        true
    }

    fn is_focusable(&self) -> bool {
        self.on_change.is_some()
    }

    fn takes_pointer(&self) -> bool {
        self.on_change.is_some()
    }
}

impl<'a, A: 'static> From<Plot<'a, A>> for Element<'a, A> {
    fn from(plot: Plot<'a, A>) -> Self {
        Element::new(Kind::Control(Box::new(plot)))
    }
}

// ========================================================================
// PlotBox Implementations
// ========================================================================

impl<A> PlotBox<A> {
    /// Where the pointer is over the data after `input`: where it moved,
    /// unless it moved off the data or is dragging the view; nowhere once
    /// it leaves, or once a key moves the crosshair, which puts the card
    /// back beside the crosshair.
    fn pointer_after(&self, input: &Input) -> Option<Point> {
        let over_data = |point: Point| {
            let is_over = self
                .layout
                .is_some_and(|layout| layout.data.contains(point));
            (is_over && self.drag.is_none()).then_some(point)
        };
        match input {
            Input::PointerMoved(point) => over_data(*point),
            Input::PointerLeft => None,
            Input::Key(_) if self.focused => None,
            _ => self.pointer,
        }
    }
}

impl<A> Widget for PlotBox<A> {
    type Output = ();
    type Response = Handled;

    /// The data, which a drag pans.
    fn drags_at(&self, point: Point) -> bool {
        let point = self.flip.point(point);
        self.layout
            .is_some_and(|layout| layout.data.contains(point))
    }

    /// Uses nothing: the plot element works out its inputs itself.
    fn handle(&mut self, _input: &Input, _cx: &mut EventCx<'_>) -> Handled {
        Handled(false)
    }

    /// Draws nothing: the plot element draws.
    fn draw(&mut self, _frame: &mut Frame, _area: Rect, _theme: &Theme) {}

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    fn is_focused(&self) -> bool {
        self.focused
    }
}

impl<A> Control for PlotBox<A> {
    type Props<'b>
        = ()
    where
        Self: 'b;
    type Value = Call<A>;

    fn sync(&mut self, _props: ()) {}

    /// Never asked: a plot takes the room its column leaves.
    fn measure(&self, _width: f32, _cx: &MeasureCx) -> f32 {
        0.0
    }

    fn changed(&self, _response: Handled) -> Option<Call<A>> {
        self.pending.take()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A plot of `count` points showing what `view` says, its panes added with
/// [`Plot::pane`]: each pane draws its [`Series`](self::model::Series) against a value axis at
/// its right, with a legend along its top, and the labels of the points
/// run along the bottom. It takes the room its column leaves. With
/// [`Plot::on_change`] the user pans, zooms, and moves a crosshair, and
/// the app keeps the view it is handed.
///
/// ```no_run
/// use misty::view::{Ohlc, Pane, PlotView, Series, plot};
/// use misty::{App, Element, Theme, ThemeToken, WindowId};
///
/// struct Prices {
///     days: Vec<String>,
///     periods: Vec<Ohlc>,
///     average: Vec<Option<f64>>,
///     volume: Vec<Option<f64>>,
///     rising: Vec<bool>,
///     view: PlotView,
///     theme: Theme,
/// }
///
/// impl App for Prices {
///     fn view(&self, _window: WindowId) -> Element<'_, Self> {
///         plot(self.view, self.periods.len())
///             .pane(
///                 Pane::new(3.0)
///                     .unit("USD")
///                     .series(Series::candles(&self.periods).named("Price"))
///                     .series(Series::line(&self.average).named("Average").tone(ThemeToken::Accent)),
///             )
///             .pane(Pane::new(1.0).series(Series::rising_columns(&self.volume, &self.rising)))
///             .labels(|day| self.days[day].clone())
///             .on_change(|app: &mut Self, view| app.view = view)
///             .name("Prices")
///             .into()
///     }
///
///     fn theme(&self) -> &Theme {
///         &self.theme
///     }
/// }
/// ```
pub fn plot<'a, A>(view: PlotView, count: usize) -> Plot<'a, A> {
    Plot {
        count,
        label_icon: None,
        labels: None,
        marks: Vec::new(),
        name: None,
        on_change: None,
        panes: Vec::new(),
        point_card: false,
        view,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(all(test, feature = "testing"))]
mod tests {
    use crate::testing::{TreeWindow, own_icons};
    use crate::{App, Icon, WindowId};

    use super::model::{Ohlc, OhlcIcons, Series};
    use super::*;
    use crate::render::image::Svg;

    /// The window's width in the tests, in physical pixels.
    const WIDTH: u32 = 800;

    /// The window's height in the tests.
    const HEIGHT: u32 = 400;

    /// A plot of a rising line the user can move around.
    struct Rising {
        point_card: bool,
        theme: Theme,
        values: Vec<Option<f64>>,
        view: PlotView,
    }

    impl App for Rising {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let plot = plot(self.view, self.values.len())
                .pane(Pane::new(1.0).series(Series::line(&self.values).named("Level")))
                .labels(|index| format!("day {index}"))
                .on_change(|app: &mut Self, view| app.view = view)
                .name("Levels");
            match self.point_card {
                true => plot.point_card().into(),
                false => plot.into(),
            }
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// A window showing the last 50 of 200 rising values.
    fn window() -> TreeWindow<Rising> {
        let app = Rising {
            point_card: false,
            theme: Theme::dark(),
            values: (0..200).map(|value| Some(f64::from(value))).collect(),
            view: PlotView::new(50),
        };
        TreeWindow::new(app, "plot", WIDTH, HEIGHT)
    }

    #[test]
    fn test_the_legend_shows_the_newest_value_and_the_bottom_labels_points() {
        let window = window();
        let text = window.drawn_text().join("\n");
        assert!(text.contains("Level 199"), "{text}");
        assert!(text.contains("day 190"), "{text}");
    }

    #[test]
    fn test_the_pointer_puts_the_crosshair_on_the_point_under_it() {
        let mut window = window();
        window.send(&Input::PointerMoved(Point::new(5.0, 100.0)));
        assert_eq!(window.app().view.cursor(), Some(150));
        let text = window.drawn_text().join("\n");
        assert!(text.contains("Level 150"), "the legend follows: {text}");
        window.send(&Input::PointerLeft);
        assert_eq!(window.app().view.cursor(), None);
    }

    #[test]
    fn test_a_point_card_reads_the_crosshairs_point_and_each_named_series() {
        let mut window = window();
        let card = |window: &TreeWindow<Rising>| {
            let text = window.drawn_text();
            let day = text
                .iter()
                .filter(|line| line.as_str() == "day 150")
                .count();
            let level = text.iter().any(|line| line.as_str() == "Level 150.00");
            (day, level)
        };
        window.send(&Input::PointerMoved(Point::new(5.0, 100.0)));
        assert_eq!(card(&window), (1, false), "the crosshair's tag alone");
        window.update(|app| app.point_card = true);
        assert_eq!(card(&window), (2, true), "the tag and the card");
        window.send(&Input::PointerLeft);
        assert_eq!(card(&window), (0, false), "no crosshair, no card");
    }

    /// A plot of one candle counted in dollars.
    struct Candle {
        icons: OhlcIcons,
        periods: [Ohlc; 1],
        theme: Theme,
    }

    impl App for Candle {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let prices = Series::candles(&self.periods)
                .named("Price")
                .price_icons(self.icons.clone());
            plot(PlotView::new(1).with_cursor(Some(0)), 1)
                .pane(Pane::new(1.0).series(prices).unit("USD"))
                .point_card()
                .into()
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    #[test]
    fn test_a_candles_prices_are_labelled_in_the_themes_words_and_its_panes_unit() {
        let mut theme = Theme::dark();
        theme.strings.price_low = "Lowest".into();
        let app = Candle {
            icons: OhlcIcons::new(),
            periods: [Ohlc::new(2.0, 4.0, 1.0, 3.0)],
            theme,
        };
        let text = TreeWindow::new(app, "plot", WIDTH, HEIGHT).drawn_text();
        let card: Vec<&str> = text
            .iter()
            .map(String::as_str)
            .filter(|line| line.ends_with("0 USD"))
            .collect();
        let starts = ["Open 2.0", "High 4.0", "Lowest 1.0", "Close 3.0"];
        assert_eq!(card.len(), starts.len(), "{text:?}");
        assert!(
            card.iter()
                .zip(starts)
                .all(|(line, start)| line.starts_with(start)),
            "{card:?}"
        );
        assert!(text.iter().any(|line| line == "USD"), "over the axis");
        let legend = text.iter().find(|line| line.starts_with("Price "));
        assert!(legend.is_some_and(|line| line.contains("Lowest 1.0")));
    }

    #[test]
    fn test_the_point_card_puts_each_icon_before_its_own_price() {
        let shown = |icons: OhlcIcons, close: f64| {
            let app = Candle {
                icons,
                periods: [Ohlc::new(2.0, 4.0, 1.0, close)],
                theme: Theme::dark(),
            };
            own_icons(TreeWindow::new(app, "plot", WIDTH, HEIGHT).frame())
        };
        let icons = OhlcIcons::new()
            .open(Icon::Home)
            .high(Icon::Star)
            .low(Icon::Heart)
            .rising(Icon::Sun)
            .falling(Icon::Moon);
        let rose = shown(icons.clone(), 3.0);
        assert_eq!(rose, [Icon::Home, Icon::Star, Icon::Heart, Icon::Sun]);
        let fell = shown(icons, 1.5);
        assert_eq!(fell, [Icon::Home, Icon::Star, Icon::Heart, Icon::Moon]);
        let only_high = OhlcIcons::new().high(Icon::Star);
        assert_eq!(shown(only_high, 3.0), [Icon::Star], "the others show none");
    }

    /// A plot of a rising line with things that happened on it.
    struct Marked {
        icon: Svg,
        theme: Theme,
        values: Vec<Option<f64>>,
        view: PlotView,
    }

    impl App for Marked {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let marks = [
                Mark::new(150, &self.icon, "Paid"),
                Mark::new(151, &self.icon, "Shipped"),
                Mark::new(20, &self.icon, "Founded"),
            ];
            plot(self.view, self.values.len())
                .pane(Pane::new(1.0).series(Series::line(&self.values).named("Level")))
                .marks(marks)
                .labels(|index| format!("day {index}"))
                .on_change(|app: &mut Self, view| app.view = view)
                .point_card()
                .into()
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    #[test]
    fn test_marks_show_where_they_are_in_sight_and_apart_and_the_card_says_them() {
        const DOT: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'><path d='M0 0h8v8H0z'/></svg>";
        let app = Marked {
            icon: Svg::parse(DOT).expect("an icon"),
            theme: Theme::dark(),
            values: (0..200).map(|value| Some(f64::from(value))).collect(),
            view: PlotView::new(200),
        };
        let mut window = TreeWindow::new(app, "plot", WIDTH, HEIGHT);
        let icons = |window: &TreeWindow<Marked>| window.frame().draw.pictures().len();
        assert_eq!(icons(&window), 2, "150 and 151 would touch");
        window.update(|app| app.view = PlotView::new(50));
        assert_eq!(icons(&window), 1, "20 is out of sight");
        window.update(|app| app.view = PlotView::new(50).with_cursor(Some(150)));
        let says = |window: &TreeWindow<Marked>, words: &str| {
            window.drawn_text().iter().any(|line| line == words)
        };
        assert!(says(&window, "Paid") && !says(&window, "Shipped"));
        assert_eq!(icons(&window), 2, "the mark's and the card's");
    }

    #[test]
    fn test_the_point_card_follows_the_pointer_and_the_keyboard_puts_it_by_the_crosshair() {
        // Where the card's line of the series starts.
        let card_at = |window: &TreeWindow<Rising>| -> Option<Point> {
            let frame = window.frame();
            [&frame.draw, &frame.overlay]
                .into_iter()
                .flat_map(|layer| layer.text())
                .filter(|segment| segment.runs.iter().any(|run| run.text.contains("Level")))
                .map(|segment| segment.origin)
                .nth(1)
        };
        let mut window = window();
        window.update(|app| app.point_card = true);
        window.send(&Input::PointerMoved(Point::new(5.0, 100.0)));
        let high = card_at(&window).expect("a card");
        window.send(&Input::PointerMoved(Point::new(5.0, 140.0)));
        assert_eq!(window.app().view.cursor(), Some(150), "the same point");
        let low = card_at(&window).expect("a card");
        assert_eq!(low.y - high.y, 40.0, "down with the pointer");
        assert!(high.x > 5.0, "right of the pointer");
        window.press("<tab> h");
        let by_key = card_at(&window).expect("a card");
        assert!(by_key.y < high.y, "back at the top beside the crosshair");
    }

    #[test]
    fn test_the_plots_words_follow_the_themes_label_font() {
        // Whether the legend, the axis, and the card are set on the cell
        // grid (no wrapping) rather than in the proportional font.
        let on_grid = |window: &TreeWindow<Rising>| -> Vec<bool> {
            let frame = window.frame();
            [&frame.draw, &frame.overlay]
                .into_iter()
                .flat_map(|layer| layer.text())
                .filter(|segment| segment.runs.iter().any(|run| run.text.contains("Level")))
                .map(|segment| segment.wrap.is_none())
                .collect()
        };
        let mut window = window();
        window.update(|app| app.point_card = true);
        window.send(&Input::PointerMoved(Point::new(5.0, 100.0)));
        let proportional = on_grid(&window);
        assert_eq!(proportional, [false, false], "the legend and the card");
        window.update(|app| app.theme = Theme::dark().with_grid_look());
        assert_eq!(
            on_grid(&window),
            [true, true],
            "a grid look sets them in cells"
        );
    }

    #[test]
    fn test_keys_move_the_crosshair_and_zoom_once_it_has_the_keyboard() {
        let mut window = window();
        window.press("<tab>");
        window.press("h");
        assert_eq!(window.app().view.cursor(), Some(198));
        window.press("-");
        assert!(window.app().view.visible(200).len() > 50, "zoomed out");
        window.press("0");
        assert_eq!(window.app().view, PlotView::new(window.app().view.span));
    }
}
