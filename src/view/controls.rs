//! The control elements of a tree, each built by a free function and
//! changed by `with`-style methods: [`button`] (and [`icon_button`]),
//! [`checkbox`], [`radio`],
//! [`select`], [`slider`], [`stepper`], [`progress`], [`text_field`], and
//! [`text_area`]. Each is *controlled*: its value comes from the app's
//! state in [`App::view`](crate::App::view), and the only way it changes
//! is through the callback it was given (`on_change`, or `on_click` for a
//! button), a closure on the app's state that misty runs once the tree is
//! dropped. A control without one is read-only: drawn disabled, and
//! described so to screen readers.
//!
//! Callbacks are `'static`: misty runs them after it drops the tree, which
//! borrows the app, so a callback cannot borrow from it too. One that needs
//! a value from `view` moves an owned copy in.

use std::borrow::Cow;
use std::convert::Infallible;
use std::rc::Rc;

use super::super::app::access::AccessAction;
use super::super::app::control::MeasureCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::geometry::Rect;
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::Input;
use super::super::render::any_icon::AnyIcon;
use super::super::widgets::button::{self, ButtonProps, ButtonResponse, ButtonVariant};
use super::super::widgets::checkbox::{self, CheckboxProps, CheckboxResponse};
use super::super::widgets::loading::LoadingIndicator;
use super::super::widgets::number_range::NumberRange;
use super::super::widgets::progress::{ProgressBar, ProgressProps};
use super::super::widgets::radio::{RadioGroup, RadioGroupProps, RadioGroupResponse};
use super::super::widgets::select::{self, SelectProps, SelectResponse};
use super::super::widgets::slider::{self, NumberProps, SliderResponse};
use super::super::widgets::stepper::{self, StepperResponse};
use super::super::widgets::text_area::{self, TextAreaProps, TextAreaResponse};
use super::super::widgets::text_field::{self, TextFieldProps, TextFieldResponse};
use super::element::{Element, Kind};
use super::node::{Call, Drawn, Spec};

// ========================================================================
// Data Structures
// ========================================================================

/// What a control runs on the app's state with the value the user changed
/// it to.
pub(crate) type Callback<A, V> = Rc<dyn Fn(&mut A, V)>;

/// A push button, or a toggle that stays pressed in, as an element. Made
/// by [`button`], or by [`icon_button`] for one showing only an icon.
pub struct Button<'a, A> {
    /// Whether a toggle is pressed in, or `None` for a push button.
    active: Option<bool>,
    /// Whether it uses compact inline padding, as in headers and toolbars.
    compact: bool,
    /// Whether it takes input.
    enabled: bool,
    /// The icon left of its label, if any.
    icon: Option<AnyIcon>,
    /// What it says; empty for an icon-only button.
    label: Cow<'a, str>,
    /// What an icon-only button is called: its tooltip and its name for
    /// screen readers.
    name: Option<&'a str>,
    /// What a click runs.
    on_click: Option<Callback<A, ()>>,
    /// Optional label color for a ghost button at rest.
    tone: Option<ThemeToken>,
    /// How it looks.
    variant: ButtonVariant,
}

/// A checkbox or a switch as an element. Made by [`checkbox`].
pub struct Checkbox<'a, A> {
    /// Whether it is on.
    checked: bool,
    /// Whether it takes input.
    enabled: bool,
    /// What it says beside its box.
    label: &'a str,
    /// Whether its label is only read to screen readers, not drawn.
    label_hidden: bool,
    /// What turning it on or off runs.
    on_change: Option<Callback<A, bool>>,
    /// Whether it is drawn as a switch rather than a box.
    switch: bool,
}

/// A column of options of which the user picks one, as an element. Made
/// by [`radio`].
pub struct Radio<'a, A, T> {
    /// The value of the chosen option.
    chosen: T,
    /// Whether it takes input.
    enabled: bool,
    /// What choosing another option runs.
    on_change: Option<Callback<A, T>>,
    /// The options, top to bottom: what each hands back, and what it says.
    options: &'a [(T, &'a str)],
}

/// A dropdown of options of which the user picks one, as an element. Made
/// by [`select`].
pub struct Select<'a, A, T> {
    /// The value of the chosen option.
    chosen: T,
    /// Whether it takes input.
    enabled: bool,
    /// What choosing another option runs.
    on_change: Option<Callback<A, T>>,
    /// The options, top to bottom: what each hands back, and what it says.
    options: Options<'a, T>,
}

/// A dropdown's options: lent by the app, or built for the view.
enum Options<'a, T> {
    /// Lent, as the app holds them.
    Lent(&'a [(T, &'a str)]),
    /// Built for the view from what the app holds.
    Owned(Vec<(T, &'a str)>),
}

/// A number picked along a track, or stepped with minus and plus buttons,
/// as an element. Made by [`slider`] and [`stepper`].
pub struct Number<A> {
    /// Whether it takes input.
    enabled: bool,
    /// Whether it is drawn as a stepper rather than a slider.
    look: NumberLook,
    /// What moving it runs.
    on_change: Option<Callback<A, f64>>,
    /// The values it takes.
    range: NumberRange,
    /// Its value.
    value: f64,
}

/// A progress bar as an element. Made by [`progress`].
pub struct Progress {
    /// How far the task has come, from 0 to 1, or `None` when not known.
    fraction: Option<f32>,
}

/// A spinning arc beside a muted message, centered in its room, shown
/// while a view's data is on the way, as an element. Made by [`loading`].
pub struct Loading<'a> {
    /// What it says beside the arc.
    message: Cow<'a, str>,
}

/// A one-line text input as an element. Made by [`text_field`].
pub struct TextField<'a, A> {
    /// What it shows at its right end while empty and without the
    /// keyboard.
    hint: &'a str,
    /// What it shows at its right end while it holds text.
    status: Cow<'a, str>,
    /// Whether it leaves its border out.
    borderless: bool,
    /// Whether its text is masked, as a password's.
    masked: bool,
    /// What Esc runs while it has the keyboard, if anything.
    on_cancel: Option<Callback<A, ()>>,
    /// What typing runs.
    on_change: Option<Callback<A, String>>,
    /// The keys it leaves that the app takes, and what runs with each.
    on_key: Option<FieldKeys<'a, A>>,
    /// What Enter runs while it has the keyboard, if anything.
    on_submit: Option<Callback<A, ()>>,
    /// What it shows while empty.
    placeholder: Cow<'a, str>,
    /// Whether its text is in the proportional font, as it is unless
    /// `monospace` puts it on the cell grid.
    proportional: bool,
    /// Whether it is a search box: a magnifying glass at its left and a
    /// button clearing it at its right.
    search: bool,
    /// Its text.
    text: &'a str,
}

/// The keys a text field leaves that the app takes: whether it takes one,
/// and what runs with it.
struct FieldKeys<'a, A> {
    /// Whether a key the field left unused is the app's.
    accepts: Box<dyn Fn(Key) -> bool + 'a>,
    /// What runs with the key.
    apply: Callback<A, Key>,
}

/// A text input of several lines as an element. Made by [`text_area`].
pub struct TextArea<'a, A> {
    /// What typing runs.
    on_change: Option<Callback<A, String>>,
    /// What it shows while empty.
    placeholder: &'a str,
    /// Whether its text is in the proportional font, as it is unless
    /// `monospace` puts it on the cell grid.
    proportional: bool,
    /// How many rows tall it is, or `None` to grow with its text.
    rows: Option<usize>,
    /// Its text.
    text: &'a str,
    /// The number the app changes whenever it changes the text.
    version: u64,
}

/// How a number element is drawn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NumberLook {
    /// A track with a knob.
    Slider,
    /// The value between minus and plus buttons.
    Stepper,
}

// ========================================================================
// Button Implementations
// ========================================================================

impl<'a, A> Button<'a, A> {
    /// This button a toggle, pressed in while `active`; its `on_click`
    /// stores the opposite.
    pub fn toggle(self, active: bool) -> Self {
        Self {
            active: Some(active),
            ..self
        }
    }

    /// This button taking input (`true`, the default), or disabled.
    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    /// This button showing `icon` (as a title bar's app buttons take) left of its label, drawn a row square in the theme's
    /// text color (muted while disabled) whatever the button's state; the
    /// button is as much wider. A button with no label shows only the icon
    /// and must be named: build it with [`icon_button`], which takes the
    /// name.
    pub fn icon(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            icon: Some(icon.into()),
            ..self
        }
    }

    /// This button in compact inline padding, for headers, breadcrumbs, and
    /// dense toolbars.
    pub fn compact(self) -> Self {
        Self {
            compact: true,
            ..self
        }
    }

    /// This button's label in `tone` when rendered as a ghost button at rest;
    /// [`ThemeToken::Muted`] lifts to the foreground under the pointer.
    pub fn tone(self, tone: ThemeToken) -> Self {
        Self {
            tone: Some(tone),
            ..self
        }
    }

    /// This button in the look `variant` rather than the default filled
    /// one, alike for a label, an icon, or both: `ButtonVariant::Ghost` is
    /// flat at rest and takes the theme's subtle hover fill only under the
    /// pointer, while pressed, and the selection fill while a toggle is
    /// pressed in, as a toolbar's buttons are; `Primary` and `Danger` fill
    /// it with the accent or the danger color. The focus ring is drawn
    /// around it in every look.
    pub fn variant(self, variant: ButtonVariant) -> Self {
        Self { variant, ..self }
    }

    /// What runs on the app's state when the user clicks the button (or
    /// presses Enter or Space on it).
    pub fn on_click(self, apply: impl Fn(&mut A) + 'static) -> Self {
        Self {
            on_click: Some(Rc::new(move |app: &mut A, ()| apply(app))),
            ..self
        }
    }
}

impl<A: 'static> Spec<A> for Button<'_, A> {
    type Widget = button::Button;

    const KIND: &'static str = "button";

    fn create(&self) -> button::Button {
        if self.label.is_empty() && self.name.is_none() {
            log::warn!(
                "view::button: a button with no label has no name for screen readers or a \
                 tooltip; build an icon-only button with `view::icon_button(icon, name)`"
            );
        }
        button::Button::new(self.label.as_ref())
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) -> ButtonProps<'b> {
        ButtonProps {
            active: self.active,
            compact: self.compact,
            enabled: self.enabled && self.on_click.is_some(),
            label: &self.label,
        }
    }

    fn call(&self, (): ()) -> Option<Call<A>> {
        call(self.on_click.as_ref(), ())
    }

    fn draw(
        &self,
        widget: &mut button::Button,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.show_icon(self.icon.as_ref(), self.name);
        widget.show_tone(self.tone);
        widget.show_variant(self.variant);
        widget.draw(frame, rect, theme).into()
    }

    /// Its label, icon, and padding, as the widget draws them.
    fn natural_width(&self, frame: &Frame, theme: &Theme) -> Option<f32> {
        Some(button::natural_width(
            frame,
            theme,
            &self.label,
            self.icon.as_ref(),
            self.compact,
        ))
    }

    fn describe(&self, widget: &button::Button, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn tips(&self, widget: &button::Button) -> Vec<(Rect, String)> {
        match (widget.drawn(), self.name) {
            (Some(rect), Some(name)) => vec![(rect, name.to_owned())],
            (None, _) | (_, None) => Vec::new(),
        }
    }

    fn act(
        &self,
        widget: &mut button::Button,
        id: FocusId,
        action: AccessAction,
    ) -> Option<ButtonResponse> {
        Some(widget.access_action(id, action))
    }
}

impl<'a, A: 'static> From<Button<'a, A>> for Element<'a, A> {
    fn from(button: Button<'a, A>) -> Self {
        Element::new(Kind::Control(Box::new(button)))
    }
}

// ========================================================================
// Checkbox Implementations
// ========================================================================

impl<'a, A> Checkbox<'a, A> {
    /// This checkbox drawn as a switch: a pill track with a knob.
    pub fn switch(self) -> Self {
        Self {
            switch: true,
            ..self
        }
    }

    /// This checkbox with its label read to screen readers but not drawn,
    /// for a row whose own label says what it turns on; fixed when the
    /// element is first built.
    pub fn label_hidden(self) -> Self {
        Self {
            label_hidden: true,
            ..self
        }
    }

    /// This checkbox taking input (`true`, the default), or disabled.
    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    /// What runs on the app's state with the new state when the user turns
    /// the checkbox on or off.
    pub fn on_change(self, apply: impl Fn(&mut A, bool) + 'static) -> Self {
        Self {
            on_change: Some(Rc::new(apply)),
            ..self
        }
    }
}

impl<A: 'static> Spec<A> for Checkbox<'_, A> {
    type Widget = checkbox::Checkbox;

    const KIND: &'static str = "checkbox";

    fn create(&self) -> checkbox::Checkbox {
        let mut widget = checkbox::Checkbox::new(self.label);
        if self.switch {
            widget = widget.switch();
        }
        if self.label_hidden {
            widget = widget.with_label_hidden();
        }
        widget
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) -> CheckboxProps<'b> {
        CheckboxProps {
            checked: self.checked,
            enabled: self.enabled && self.on_change.is_some(),
            label: self.label,
        }
    }

    fn call(&self, checked: bool) -> Option<Call<A>> {
        call(self.on_change.as_ref(), checked)
    }

    fn draw(
        &self,
        widget: &mut checkbox::Checkbox,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.draw(frame, rect, theme).into()
    }

    fn describe(&self, widget: &checkbox::Checkbox, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(
        &self,
        widget: &mut checkbox::Checkbox,
        id: FocusId,
        action: AccessAction,
    ) -> Option<CheckboxResponse> {
        Some(widget.access_action(id, action))
    }
}

impl<'a, A: 'static> From<Checkbox<'a, A>> for Element<'a, A> {
    fn from(checkbox: Checkbox<'a, A>) -> Self {
        Element::new(Kind::Control(Box::new(checkbox)))
    }
}

// ========================================================================
// Radio Implementations
// ========================================================================

impl<'a, A, T> Radio<'a, A, T> {
    /// This group taking input (`true`, the default), or disabled.
    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    /// What runs on the app's state with the chosen option's value when the
    /// user picks another option.
    pub fn on_change(self, apply: impl Fn(&mut A, T) + 'static) -> Self {
        Self {
            on_change: Some(Rc::new(apply)),
            ..self
        }
    }
}

impl<A: 'static, T: Clone + PartialEq + 'static> Spec<A> for Radio<'_, A, T> {
    type Widget = RadioGroup<T>;

    const KIND: &'static str = "radio";

    fn create(&self) -> RadioGroup<T> {
        RadioGroup::new()
    }

    fn props<'b>(&'b self, name: Option<&'b str>) -> RadioGroupProps<'b, T> {
        RadioGroupProps {
            chosen: &self.chosen,
            enabled: self.enabled && self.on_change.is_some(),
            label: name,
            options: self.options,
        }
    }

    fn call(&self, value: T) -> Option<Call<A>> {
        call(self.on_change.as_ref(), value)
    }

    fn draw(
        &self,
        widget: &mut RadioGroup<T>,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.draw(frame, rect, theme).into()
    }

    fn describe(&self, widget: &RadioGroup<T>, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(
        &self,
        widget: &mut RadioGroup<T>,
        id: FocusId,
        action: AccessAction,
    ) -> Option<RadioGroupResponse<T>> {
        Some(widget.access_action(id, action))
    }
}

impl<'a, A: 'static, T: Clone + PartialEq + 'static> From<Radio<'a, A, T>> for Element<'a, A> {
    fn from(radio: Radio<'a, A, T>) -> Self {
        Element::new(Kind::Control(Box::new(radio)))
    }
}

// ========================================================================
// Select Implementations
// ========================================================================

impl<'a, A, T> Select<'a, A, T> {
    /// This select taking input (`true`, the default), or disabled.
    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    /// What runs on the app's state with the chosen option's value when the
    /// user picks another option.
    pub fn on_change(self, apply: impl Fn(&mut A, T) + 'static) -> Self {
        Self {
            on_change: Some(Rc::new(apply)),
            ..self
        }
    }
}

impl<A: 'static, T: Clone + PartialEq + 'static> Spec<A> for Select<'_, A, T> {
    type Widget = select::Select<T>;

    const KIND: &'static str = "select";

    fn create(&self) -> select::Select<T> {
        select::Select::new()
    }

    fn props<'b>(&'b self, name: Option<&'b str>) -> SelectProps<'b, T> {
        SelectProps {
            chosen: &self.chosen,
            enabled: self.enabled && self.on_change.is_some(),
            label: name,
            options: match &self.options {
                Options::Lent(options) => options,
                Options::Owned(options) => options,
            },
        }
    }

    fn call(&self, value: T) -> Option<Call<A>> {
        call(self.on_change.as_ref(), value)
    }

    /// Draws the box in `rect` and, while open, the list in the frame's
    /// overlay: the popup the store traps the focus in.
    fn draw(
        &self,
        widget: &mut select::Select<T>,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        let layer = widget.draw(frame, rect, theme);
        Drawn {
            hit: rect,
            layer,
            over: None,
        }
    }

    fn describe(&self, widget: &select::Select<T>, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(
        &self,
        widget: &mut select::Select<T>,
        id: FocusId,
        action: AccessAction,
    ) -> Option<SelectResponse<T>> {
        Some(widget.access_action(id, action))
    }

    fn has_layer(widget: &select::Select<T>) -> bool {
        widget.is_open()
    }
}

impl<'a, A: 'static, T: Clone + PartialEq + 'static> From<Select<'a, A, T>> for Element<'a, A> {
    fn from(select: Select<'a, A, T>) -> Self {
        Element::new(Kind::Control(Box::new(select)))
    }
}

// ========================================================================
// Number Implementations
// ========================================================================

impl<A> Number<A> {
    /// This control taking input (`true`, the default), or disabled.
    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    /// What runs on the app's state with the new value when the user moves
    /// it.
    pub fn on_change(self, apply: impl Fn(&mut A, f64) + 'static) -> Self {
        Self {
            on_change: Some(Rc::new(apply)),
            ..self
        }
    }

    /// The props for its widget, named `name`.
    fn number_props<'b>(&self, name: Option<&'b str>) -> NumberProps<'b> {
        NumberProps {
            enabled: self.enabled && self.on_change.is_some(),
            label: name,
            range: self.range,
            value: self.value,
        }
    }
}

impl<A: 'static> From<Number<A>> for Element<'_, A> {
    fn from(number: Number<A>) -> Self {
        let kind = match number.look {
            NumberLook::Slider => Kind::Control(Box::new(SliderSpec(number))),
            NumberLook::Stepper => Kind::Control(Box::new(StepperSpec(number))),
        };
        Element::new(kind)
    }
}

/// A [`Number`] drawn as a slider.
struct SliderSpec<A>(Number<A>);

/// A [`Number`] drawn as a stepper.
struct StepperSpec<A>(Number<A>);

impl<A: 'static> Spec<A> for SliderSpec<A> {
    type Widget = slider::Slider;

    const KIND: &'static str = "slider";

    fn create(&self) -> slider::Slider {
        slider::Slider::new(self.0.range, self.0.value)
    }

    fn props<'b>(&'b self, name: Option<&'b str>) -> NumberProps<'b> {
        self.0.number_props(name)
    }

    fn call(&self, value: f64) -> Option<Call<A>> {
        call(self.0.on_change.as_ref(), value)
    }

    fn draw(
        &self,
        widget: &mut slider::Slider,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.draw(frame, rect, theme);
        rect.into()
    }

    fn describe(&self, widget: &slider::Slider, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(
        &self,
        widget: &mut slider::Slider,
        id: FocusId,
        action: AccessAction,
    ) -> Option<SliderResponse> {
        Some(widget.access_action(id, action))
    }
}

impl<A: 'static> Spec<A> for StepperSpec<A> {
    type Widget = stepper::Stepper;

    const KIND: &'static str = "stepper";

    fn create(&self) -> stepper::Stepper {
        stepper::Stepper::new(self.0.range, self.0.value)
    }

    fn props<'b>(&'b self, name: Option<&'b str>) -> NumberProps<'b> {
        self.0.number_props(name)
    }

    fn call(&self, value: f64) -> Option<Call<A>> {
        call(self.0.on_change.as_ref(), value)
    }

    fn draw(
        &self,
        widget: &mut stepper::Stepper,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.draw(frame, rect, theme);
        rect.into()
    }

    fn describe(&self, widget: &stepper::Stepper, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(
        &self,
        widget: &mut stepper::Stepper,
        id: FocusId,
        action: AccessAction,
    ) -> Option<StepperResponse> {
        Some(widget.access_action(id, action))
    }
}

// ========================================================================
// Progress Implementations
// ========================================================================

impl<A: 'static> Spec<A> for Progress {
    type Widget = ProgressBar;

    const KIND: &'static str = "progress";

    fn create(&self) -> ProgressBar {
        ProgressBar::new()
    }

    fn props<'b>(&'b self, name: Option<&'b str>) -> ProgressProps<'b> {
        ProgressProps {
            fraction: self.fraction,
            label: name,
        }
    }

    fn call(&self, value: Infallible) -> Option<Call<A>> {
        match value {}
    }

    fn draw(
        &self,
        widget: &mut ProgressBar,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.draw(frame, rect, theme);
        rect.into()
    }

    fn describe(&self, widget: &ProgressBar, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(&self, _widget: &mut ProgressBar, _id: FocusId, _action: AccessAction) -> Option<()> {
        None
    }

    fn is_focusable(&self) -> bool {
        false
    }
}

impl<A: 'static> From<Progress> for Element<'_, A> {
    fn from(progress: Progress) -> Self {
        Element::new(Kind::Control(Box::new(progress)))
    }
}

impl<A: 'static> Spec<A> for Loading<'_> {
    type Widget = LoadingIndicator;

    const KIND: &'static str = "loading";

    fn create(&self) -> LoadingIndicator {
        LoadingIndicator::new(self.message.as_ref())
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) -> &'b str {
        &self.message
    }

    fn call(&self, value: Infallible) -> Option<Call<A>> {
        match value {}
    }

    fn draw(
        &self,
        widget: &mut LoadingIndicator,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.draw(frame, rect, theme);
        rect.into()
    }

    fn describe(&self, widget: &LoadingIndicator, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(
        &self,
        _widget: &mut LoadingIndicator,
        _id: FocusId,
        _action: AccessAction,
    ) -> Option<()> {
        None
    }

    fn is_focusable(&self) -> bool {
        false
    }
}

impl<'a, A: 'static> From<Loading<'a>> for Element<'a, A> {
    fn from(loading: Loading<'a>) -> Self {
        Element::new(Kind::Control(Box::new(loading)))
    }
}

// ========================================================================
// TextField Implementations
// ========================================================================

impl<'a, A> TextField<'a, A> {
    /// This field masking its text, as a password field does, while the
    /// app builds it so: a dot for each character, nothing copied or cut
    /// to the clipboard, and a password field to screen readers, as
    /// [`TextField::with_mask`](crate::widgets::TextField::with_mask) says. The
    /// text still reaches [`TextField::on_change`].
    pub fn masked(self) -> Self {
        Self {
            masked: true,
            ..self
        }
    }

    /// This field showing `placeholder` while it is empty.
    pub fn placeholder(self, placeholder: impl Into<Cow<'a, str>>) -> Self {
        Self {
            placeholder: placeholder.into(),
            ..self
        }
    }

    /// This field handing the app the keys it leaves that `accepts` takes,
    /// running `apply` with each while it has the keyboard: a search box's
    /// Up and Down through earlier searches, say. Such a key goes no
    /// further, so an arrow taken this way does not move the focus.
    pub fn on_key(
        self,
        accepts: impl Fn(Key) -> bool + 'a,
        apply: impl Fn(&mut A, Key) + 'static,
    ) -> Self {
        Self {
            on_key: Some(FieldKeys {
                accepts: Box::new(accepts),
                apply: Rc::new(apply),
            }),
            ..self
        }
    }

    /// This field showing `hint` at its right end, muted, while it is
    /// empty and without the keyboard: the key that reaches it, say.
    pub fn hint(self, hint: &'a str) -> Self {
        Self { hint, ..self }
    }

    /// This field showing `status` at its right end, muted, while it holds
    /// text: how many rows a filter's text matched, say.
    pub fn status(self, status: impl Into<Cow<'a, str>>) -> Self {
        Self {
            status: status.into(),
            ..self
        }
    }

    /// This field with no border, its background alone: for a field in a
    /// header line. Fixed when the element is first built.
    pub fn borderless(self) -> Self {
        Self {
            borderless: true,
            ..self
        }
    }

    /// This field as a search box: a magnifying glass at its left, and at
    /// its right, while it holds text, a button that clears it, running
    /// [`TextField::on_change`] with the empty text; fixed when the element
    /// is first built.
    pub fn search(self) -> Self {
        Self {
            search: true,
            ..self
        }
    }

    /// This input on the monospace cell grid, each character a cell wide,
    /// as code wants, rather than in the proportional font a field's text is set
    /// in; fixed when the element is first built.
    pub fn monospace(self) -> Self {
        Self {
            proportional: false,
            ..self
        }
    }

    /// This input in the proportional font, as every input is unless
    /// [`TextField::monospace`] puts it on the cell grid.
    #[deprecated(
        note = "inputs are proportional by default; drop the call, or use `monospace` for the cell grid"
    )]
    pub fn proportional(self) -> Self {
        Self {
            proportional: true,
            ..self
        }
    }

    /// What runs on the app's state with the new text when the user edits
    /// it.
    pub fn on_change(self, apply: impl Fn(&mut A, String) + 'static) -> Self {
        Self {
            on_change: Some(Rc::new(apply)),
            ..self
        }
    }

    /// What runs on the app's state when the user presses Enter (no
    /// modifiers) in the field: run a search, accept a page number. The
    /// field takes the key, so it reaches no other element nor
    /// [`App::key`](crate::App::key); the text is the app's already,
    /// stored by [`TextField::on_change`]. Without it, Enter goes on as
    /// any key the field leaves.
    pub fn on_submit(self, apply: impl Fn(&mut A) + 'static) -> Self {
        Self {
            on_submit: Some(Rc::new(move |app: &mut A, ()| apply(app))),
            ..self
        }
    }

    /// What runs on the app's state when the user presses Esc (no
    /// modifiers) in the field: close a find bar, give up an edit. The
    /// field takes the key, as [`TextField::on_submit`] takes Enter;
    /// without it, Esc goes on (a modal layer's or the app's).
    pub fn on_cancel(self, apply: impl Fn(&mut A) + 'static) -> Self {
        Self {
            on_cancel: Some(Rc::new(move |app: &mut A, ()| apply(app))),
            ..self
        }
    }
}

impl<A: 'static> Spec<A> for TextField<'_, A> {
    type Widget = text_field::TextField;

    const KIND: &'static str = "text_field";

    fn create(&self) -> text_field::TextField {
        let mut field = text_field::TextField::new().with_frame();
        if !self.proportional {
            field = field.with_monospace_font();
        }
        if self.search {
            field = field.with_search();
        }
        if self.borderless {
            field = field.without_border();
        }
        field.set_masked(self.masked);
        field
    }

    fn props<'b>(&'b self, name: Option<&'b str>) -> TextFieldProps<'b> {
        TextFieldProps {
            label: name,
            placeholder: &self.placeholder,
            text: self.text,
        }
    }

    fn call(&self, text: String) -> Option<Call<A>> {
        call(self.on_change.as_ref(), text)
    }

    fn draw(
        &self,
        widget: &mut text_field::TextField,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        // Copied in each frame rather than through the props, whose
        // fields apps build as literals.
        widget.set_masked(self.masked);
        widget.set_hint(self.hint);
        widget.set_status(&self.status);
        widget.draw(frame, rect, theme);
        rect.into()
    }

    fn describe(&self, widget: &text_field::TextField, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(
        &self,
        widget: &mut text_field::TextField,
        id: FocusId,
        action: AccessAction,
    ) -> Option<TextFieldResponse> {
        Some(widget.access_action(id, action))
    }

    fn caret(&self, widget: &text_field::TextField) -> Option<Rect> {
        widget.cursor_area()
    }

    /// Its border turns the accent color while it has the keyboard; a
    /// ring around that would only thicken it.
    fn draws_focus_ring(&self) -> bool {
        false
    }

    /// Enter with `on_submit`, Esc with `on_cancel`, and a key the app
    /// takes with `on_key`.
    fn unused(&self, widget: &text_field::TextField, input: &Input) -> Option<Call<A>> {
        let key = widget.typed(input.key()?);
        if let Some(keys) = &self.on_key
            && (keys.accepts)(key)
        {
            return call(Some(&keys.apply), key);
        }
        let apply = match key {
            key if key == Key::new(KeyCode::Enter, Mods::NONE) => self.on_submit.as_ref(),
            key if key == Key::new(KeyCode::Esc, Mods::NONE) => self.on_cancel.as_ref(),
            _ => None,
        };
        call(apply, ())
    }
}

impl<'a, A: 'static> From<TextField<'a, A>> for Element<'a, A> {
    fn from(field: TextField<'a, A>) -> Self {
        Element::new(Kind::Control(Box::new(field)))
    }
}

// ========================================================================
// TextArea Implementations
// ========================================================================

impl<'a, A> TextArea<'a, A> {
    /// This area showing `placeholder` while it is empty.
    pub fn placeholder(self, placeholder: &'a str) -> Self {
        Self {
            placeholder,
            ..self
        }
    }

    /// This input on the monospace cell grid, each character a cell wide,
    /// as code wants, rather than in the proportional font an area's text is set
    /// in; fixed when the element is first built.
    pub fn monospace(self) -> Self {
        Self {
            proportional: false,
            ..self
        }
    }

    /// This input in the proportional font, as every input is unless
    /// [`TextArea::monospace`] puts it on the cell grid.
    #[deprecated(
        note = "inputs are proportional by default; drop the call, or use `monospace` for the cell grid"
    )]
    pub fn proportional(self) -> Self {
        Self {
            proportional: true,
            ..self
        }
    }

    /// This area `rows` rows tall, scrolling a longer text, rather than
    /// growing with its text.
    pub fn rows(self, rows: usize) -> Self {
        Self {
            rows: Some(rows),
            ..self
        }
    }

    /// What runs on the app's state with the new text when the user edits
    /// it. The callback stores the text and changes the version the area
    /// was built with, as every change of the text must.
    pub fn on_change(self, apply: impl Fn(&mut A, String) + 'static) -> Self {
        Self {
            on_change: Some(Rc::new(apply)),
            ..self
        }
    }
}

impl<A: 'static> Spec<A> for TextArea<'_, A> {
    type Widget = text_area::TextArea;

    const KIND: &'static str = "text_area";

    fn create(&self) -> text_area::TextArea {
        let area = text_area::TextArea::new().with_frame();
        match self.proportional {
            true => area,
            false => area.with_monospace_font(),
        }
    }

    fn props<'b>(&'b self, name: Option<&'b str>) -> TextAreaProps<'b> {
        TextAreaProps {
            label: name,
            placeholder: self.placeholder,
            text: self.text,
            version: self.version,
        }
    }

    fn call(&self, text: String) -> Option<Call<A>> {
        call(self.on_change.as_ref(), text)
    }

    fn draw(
        &self,
        widget: &mut text_area::TextArea,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.draw(frame, rect, theme);
        rect.into()
    }

    fn describe(&self, widget: &text_area::TextArea, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(
        &self,
        widget: &mut text_area::TextArea,
        id: FocusId,
        action: AccessAction,
    ) -> Option<TextAreaResponse> {
        Some(widget.access_action(id, action))
    }

    fn fixed_height(&self, cx: &MeasureCx) -> Option<f32> {
        self.rows.map(|rows| (rows as f32 * cx.cell.height).round())
    }

    fn caret(&self, widget: &text_area::TextArea) -> Option<Rect> {
        widget.cursor_area()
    }

    /// Its border turns the accent color while it has the keyboard, as a
    /// field's does.
    fn draws_focus_ring(&self) -> bool {
        false
    }
}

impl<'a, A: 'static> From<TextArea<'a, A>> for Element<'a, A> {
    fn from(area: TextArea<'a, A>) -> Self {
        Element::new(Kind::Control(Box::new(area)))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A push button saying `label`; [`Button::toggle`] makes it a toggle.
/// In a row it is as wide as its label, icon, and padding, so a row of
/// buttons packs to their sizes; [`Element::grow`] or [`Element::width`]
/// gives it a share of the row or a width instead, its face still drawn
/// at the left of that room.
pub fn button<'a, A>(label: impl Into<Cow<'a, str>>) -> Button<'a, A> {
    Button {
        active: None,
        compact: false,
        enabled: true,
        icon: None,
        label: label.into(),
        name: None,
        on_click: None,
        tone: None,
        variant: ButtonVariant::Default,
    }
}

/// A push button showing only `icon`, drawn a row square
/// in the theme's text color, called `name`: the tooltip shown while the
/// pointer rests on it and its name for screen readers, which an icon
/// alone cannot give. As square as it is tall; [`Button::toggle`] makes it
/// a toggle.
pub fn icon_button<'a, A>(icon: impl Into<AnyIcon>, name: &'a str) -> Button<'a, A> {
    Button {
        icon: Some(icon.into()),
        name: Some(name),
        ..button("")
    }
}

/// A checkbox saying `label`, on while `checked`.
pub fn checkbox<'a, A>(label: &'a str, checked: bool) -> Checkbox<'a, A> {
    Checkbox {
        checked,
        enabled: true,
        label,
        label_hidden: false,
        on_change: None,
        switch: false,
    }
}

/// A radio group of `options`, each a value and what it says, top to
/// bottom; the option whose value is `chosen` is checked (a value no option
/// has leaves none checked).
pub fn radio<'a, A, T: Clone>(options: &'a [(T, &'a str)], chosen: &T) -> Radio<'a, A, T> {
    Radio {
        chosen: chosen.clone(),
        enabled: true,
        on_change: None,
        options,
    }
}

/// A dropdown of `options`, each a value and what it says, top to bottom,
/// showing the option whose value is `chosen` (the first when none has
/// it). Enter, Space, or a click opens its list over the window, which
/// keeps the keyboard until Esc, a choice, or a click outside closes it,
/// and the focus goes back to the box.
pub fn select<'a, A, T: Clone>(options: &'a [(T, &'a str)], chosen: &T) -> Select<'a, A, T> {
    Select {
        chosen: chosen.clone(),
        enabled: true,
        on_change: None,
        options: Options::Lent(options),
    }
}

/// A dropdown as [`select`] makes, of `options` built for the view (what
/// the app holds paired with its values) rather than lent.
pub fn select_owned<'a, A, T: Clone>(options: Vec<(T, &'a str)>, chosen: &T) -> Select<'a, A, T> {
    Select {
        options: Options::Owned(options),
        ..select(&[], chosen)
    }
}

/// A slider picking a number in `range` along a track, at `value`.
pub fn slider<A>(range: NumberRange, value: f64) -> Number<A> {
    number(NumberLook::Slider, range, value)
}

/// A stepper stepping a number in `range` with minus and plus buttons, at
/// `value`.
pub fn stepper<A>(range: NumberRange, value: f64) -> Number<A> {
    number(NumberLook::Stepper, range, value)
}

/// A progress bar `fraction` (0 to 1) of the way along, or sweeping when
/// `fraction` is `None`, for a task of unknown length.
pub fn progress(fraction: Option<f32>) -> Progress {
    Progress { fraction }
}

/// A spinning arc beside `message` in the muted color, centered in the
/// room it is given: what a view shows while its data is on the way, in
/// place of the view or a part of it. Screen readers hear a busy status.
pub fn loading<'a>(message: impl Into<Cow<'a, str>>) -> Loading<'a> {
    Loading {
        message: message.into(),
    }
}

/// A framed one-line text input holding `text`, in the proportional font.
pub fn text_field<'a, A>(text: &'a str) -> TextField<'a, A> {
    TextField {
        hint: "",
        status: Cow::Borrowed(""),
        borderless: false,
        masked: false,
        on_cancel: None,
        on_change: None,
        on_key: None,
        on_submit: None,
        placeholder: Cow::Borrowed(""),
        proportional: true,
        search: false,
        text,
    }
}

/// A framed text input of several lines holding `text`, at `version`: a
/// number the app changes whenever it changes the text, so a rebuild
/// compares the number rather than the whole text. Its text is in the
/// proportional font.
pub fn text_area<'a, A>(text: &'a str, version: u64) -> TextArea<'a, A> {
    TextArea {
        on_change: None,
        placeholder: "",
        proportional: true,
        rows: None,
        text,
        version,
    }
}

/// A number element of `look`.
fn number<A>(look: NumberLook, range: NumberRange, value: f64) -> Number<A> {
    Number {
        enabled: true,
        look,
        on_change: None,
        range,
        value,
    }
}

/// The callback call of `apply`, if any, with `value`.
pub(crate) fn call<A: 'static, V: 'static>(
    apply: Option<&Callback<A, V>>,
    value: V,
) -> Option<Call<A>> {
    let apply = Rc::clone(apply?);
    Some(Box::new(move |app: &mut A| apply(app, value)))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TreeWindow;
    use crate::view::element::column;
    use crate::{App, AppCx, WindowId};

    /// An app with a find field and a button after it, recording what
    /// reaches it.
    struct Finder {
        /// Whether the field takes Esc.
        cancels: bool,
        /// How many times the field was cancelled.
        cancelled: usize,
        /// How many times the button was clicked.
        clicks: usize,
        /// The keys no element took.
        keys: Vec<Key>,
        /// The keys the field handed over through `on_key`.
        taken: Vec<Key>,
        /// Whether the field is on the monospace cell grid.
        monospace: bool,
        /// The field's text.
        query: String,
        /// The queries submitted.
        submitted: Vec<String>,
        /// The colors it is drawn in.
        theme: Theme,
    }

    impl App for Finder {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let down = Key::new(KeyCode::Down, Mods::NONE);
            let field = text_field(&self.query)
                .on_change(|app: &mut Self, query| app.query = query)
                .on_key(
                    move |key| key == down,
                    |app: &mut Self, key| app.taken.push(key),
                )
                .on_submit(|app: &mut Self| app.submitted.push(app.query.clone()));
            let field = match self.cancels {
                true => field.on_cancel(|app: &mut Self| app.cancelled += 1),
                false => field,
            };
            let field = match self.monospace {
                true => field.monospace(),
                false => field,
            };
            column([
                field.into(),
                button("Next")
                    .on_click(|app: &mut Self| app.clicks += 1)
                    .into(),
            ])
        }

        fn key(&mut self, key: Key, _cx: &mut AppCx<'_>) -> bool {
            self.keys.push(key);
            true
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// A window showing a finder whose field takes Esc when `cancels`.
    fn window(cancels: bool) -> TreeWindow<Finder> {
        finder_window(cancels, false)
    }

    /// A window showing a finder whose field takes Esc when `cancels` and
    /// is on the monospace cell grid when `monospace`.
    fn finder_window(cancels: bool, monospace: bool) -> TreeWindow<Finder> {
        let finder = Finder {
            cancels,
            cancelled: 0,
            clicks: 0,
            keys: Vec::new(),
            monospace,
            taken: Vec::new(),
            query: String::new(),
            submitted: Vec::new(),
            theme: Theme::dark(),
        };
        TreeWindow::new(finder, "t", 400, 200)
    }

    #[test]
    fn test_a_key_the_field_hands_the_app_goes_no_further_and_moves_no_focus() {
        let mut window = window(false);
        window.type_text("a");
        window.press("<down>");
        assert_eq!(window.app().taken, [Key::new(KeyCode::Down, Mods::NONE)]);
        window.type_text("b");
        assert_eq!(window.app().query, "ab", "the field kept the keyboard");
        window.press("<up>");
        assert!(
            window.app().taken.len() == 1,
            "a key it does not take passes on"
        );
    }

    #[test]
    fn test_enter_in_a_field_submits_it_and_esc_cancels_it_when_asked() {
        let mut window = window(true);
        window.type_text("pdf");
        window.press("<cr> <esc>");
        let app = window.app();
        assert_eq!(app.submitted, ["pdf"]);
        assert_eq!(app.cancelled, 1);
        assert!(app.keys.is_empty(), "the field took both keys");
        assert_eq!(app.clicks, 0);
        // Shift+Enter is not a submit; it goes on as before.
        window.press("S-<cr>");
        assert_eq!(window.app().submitted.len(), 1);
        assert_eq!(window.app().keys.len(), 1);
    }

    #[test]
    fn test_esc_in_a_field_without_on_cancel_goes_on_to_the_app() {
        let mut window = window(false);
        window.press("<esc>");
        assert_eq!(window.app().keys, [Key::new(KeyCode::Esc, Mods::NONE)]);
    }

    #[test]
    fn test_a_field_sets_narrow_letters_closer_than_a_monospace_one() {
        let caret_after_narrow_letters = |monospace| {
            let mut window = finder_window(false, monospace);
            window.type_text("iiiiiiii");
            window.ime_area().expect("the caret").x
        };
        assert!(caret_after_narrow_letters(false) < caret_after_narrow_letters(true));
    }
}
