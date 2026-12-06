# Interaction States Design

A record of how misty draws a control under the pointer, pressed, selected, focused, or disabled, kept for contributors; to use misty, read [getting-started.md](../getting-started.md) and the API docs.

Status: built. The owner took the recommendation on each decision in section 8; section 9 says where the build departed from the proposal and why.

This document proposes one way for every misty widget and element to show its state: a small set of roles, each with a look per state, and hover and press drawn as translucent layers that stack when one control sits inside another. It replaces the colors each widget picks for itself today, in one pass.

## 1. The Problem

A user reads a window by its light: what is under the pointer lights up, so they can see what a click will hit. Misty has no shared idea of that light. Each widget picks its own, and they disagree:

| Widget | Its hover today |
| --- | --- |
| `Button` | foreground over the fill at alpha 28 (`HOVER_TINT`), no fade |
| `TabStrip` tab | `theme.hover`, plus a border mixed from the foreground |
| `TabStrip` close | `theme.hover` mixed 14% toward the foreground (`CLOSE_HOVER_SHARE`) |
| `CompletionList` row | the popup's fill mixed 6% toward the foreground |
| `TitleBar`, `StatusBar` | `theme.hover` as a square `fill_rect`, no corner radius |
| `CloseButton`, `Stepper` | `theme.hover` through `Shape::highlight`, rounded |
| A page's rows | `ThemeToken::Hover` in some places, `ThemeToken::CursorLine` in others |

Some fade in over `DEFAULT_HOVER_FADE`; `Button` lights at once (`hover_light`). About forty widget files and six view files each carry their own version, so a theme that changes `hover` changes some of them and not others, and an app that sets its own (Winter mixes `menu_hover_bg` toward the foreground) gets a window that lights three ways.

### Controls inside controls

The element tree decides hover per element: an element is hovered when the pointer is inside its rectangle (`store.rs`, `kept.is_hovered()`). With the pointer on a button inside a pressable row, the row and the button both report hovered, and both fill with `theme.hover`. The button's fill lands on the same color as the row's, so the user cannot see that the button, not the row, takes the click. `TabStrip` fixes its own case by hand, which is why its close button mixes 14% further toward the foreground. Every other nesting (a row's action button, a card's menu, a header's control) has the bug.

### Selected and hovered

A selected row is filled with `selected_row`. A hovered row is filled with `hover`. A row that is both is filled with one or the other, depending on the widget, so either the selection disappears under the pointer or the pointer shows nothing. Winter works around it in its own rule: list rows take `Element::hover_border`, an outline, so the selected fill shows through.

## 2. Constraints

Beyond the rules in `AGENTS.md`:

- **One pass, no second way.** The old per-widget colors and `Element::hover_background` go when the new looks arrive; nothing keeps both.
- **The theme stays plain data.** A theme is colors, sizes, and numbers an app can set or read from a theme file. No closures.
- **Every surface works.** A state must read on the window's background, a bar, a popup, a selected row, and the accent, in the dark and the light theme, with no widget knowing which it sits on.
- **Only a link gets the hand cursor**, as now; this design is about color and outline, not pointer shapes.
- **The existing tests stay meaningful.** Tests that assert a hovered pixel equals `theme.hover` change to assert what the look says, not disappear.

## 3. Recommendation

Adopt **roles with a look per state, and hover and press as state layers**.

1. **A state layer is the foreground at a low alpha, drawn over whatever is under the control.** Hover is one strength, press a stronger one. Because it is translucent, it reads on any surface, and because layers are painted in tree order, a hovered control inside a hovered container comes out one step stronger than the container, with no special case.
2. **A role names what kind of thing a control is**, and the theme gives each role its look per state: its resting fill, its border, its ink, and how it shows hover, press, selection, and focus. Widgets ask the theme for the look of their role in their state and draw what they get.
3. **Hover has one target.** Each frame, the element tree picks the innermost element under the pointer that takes a press. That one is hovered. The elements around it are marked as holding the hover, and their role decides whether they light too.

### Why not the other two

**One better `hover` color, used everywhere.** It fixes the inconsistent recipes but not nesting: two controls in the same color still look like one. It also fails on surfaces the color was not chosen for (a hover on a selected row, a hover on the accent).

**Per-widget hover colors in the theme** (`tab_hover`, `row_hover`, `button_hover`). Each new widget adds a color, themes fall behind, and nesting still needs every pair of widgets handled by hand. It turns today's forty recipes into forty theme fields.

**State layers** are what desktop and web toolkits that solved this converged on (Material's state layers, the overlay most native list views draw). They need two numbers in the theme, not a color per widget, and they compose by construction.

## 4. Proposed API

### 4.1 State

```rust
/// What a control is doing, for the theme to choose its look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Interaction {
    /// How lit by the pointer it is, 0 (not) to 1 (fully), as the hover
    /// fade stands: the target under the pointer.
    pub hover: f32,
    /// A control inside it is the hover target.
    pub holds_hover: bool,
    /// The pointer is pressed on it.
    pub pressed: bool,
    /// It is the selected item of its list, or a toggle that is on.
    pub selected: bool,
    /// Its list or view has the keyboard (selection reads stronger).
    pub focused_view: bool,
    /// It has the keyboard focus (the focus ring shows).
    pub focused: bool,
    /// It takes no input.
    pub disabled: bool,
}
```

`hover` is a number, not a flag, so the fade lives in one place: the store keeps a fade per hover target and hands widgets its current value, and `Button`'s instant light and `TabStrip`'s fade become the same.

### 4.2 Roles and looks

```rust
/// What kind of control a look is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Role {
    /// A push button, a stepper's buttons, a select's face: a shape at
    /// rest, filled with `control`.
    Control,
    /// A row of a list, a menu item, a tab, a tile: no fill at rest,
    /// filled when selected.
    Item,
    /// An icon button, a close cross, a bar's segment: nothing at rest,
    /// lit only under the pointer.
    Quiet,
    /// A control that destroys something (a window's close button):
    /// `danger` under the pointer, its ink `on_danger`.
    Danger,
}

/// How to draw a control in one state, resolved from its role.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Its own fill, under any layer: `control` at rest for a button,
    /// `selected_row` for a selected item, `None` for none.
    pub fill: Option<Rgba>,
    /// The state layer over the fill: the foreground at the hover or the
    /// press alpha, scaled by the hover fade; `None` at rest.
    pub layer: Option<Rgba>,
    /// Its outline, if its state draws one.
    pub border: Option<Border>,
    /// The color of its text and icons.
    pub ink: Rgb,
    /// Its corner radius, from the theme's shape.
    pub corner_radius: f32,
}

impl Theme {
    /// The look of a control of `role` in `state`.
    pub fn look(&self, role: Role, state: Interaction, scale_factor: f64) -> Look;
}

impl Frame {
    /// Draws a look's fill, then its layer, then its border, over `rect`.
    pub fn draw_look(&mut self, rect: Rect, look: &Look);
}
```

A widget with several parts (a tab strip's tabs and their close buttons, a title bar's buttons) asks for one look per part, with the part's own `Interaction`. That is how the close button inside a hovered tab gets `hover` while its tab gets `holds_hover`.

### 4.3 How a look is resolved

Each role is data in the theme:

```rust
pub struct RoleLook {
    /// The fill at rest, as a token.
    pub rest: Option<ThemeToken>,
    /// The fill when selected, and when selected in a view without the
    /// keyboard.
    pub selected: Option<ThemeToken>,
    pub selected_unfocused: Option<ThemeToken>,
    /// How it shows the pointer: a layer, an outline, or both.
    pub hover: HoverShow,
    /// Whether it lights while a control inside it is the hover target.
    pub lit_while_holding: bool,
}

pub enum HoverShow {
    Layer,
    Outline(ThemeToken),
    LayerAndOutline(ThemeToken),
    /// A fill of its own instead of a layer, with this ink (Danger).
    Fill { fill: ThemeToken, ink: ThemeToken },
}
```

Then `look` is a few lines, the same for every widget:

1. `fill` is `selected` (or `selected_unfocused`) when the state is selected, else `rest`.
2. `layer` is the foreground at `theme.states.press` when pressed, else at `theme.states.hover * state.hover`, else at `theme.states.hover` when it holds the hover and its role lights while holding. `None` when disabled.
3. `border` is the role's outline while hovered, if its `HoverShow` draws one.
4. `ink` is `muted` when disabled, `on_danger` for a lit `Danger`, else `foreground`.

The built-in roles:

| Role | Rest | Selected | Hover | Lit while holding |
| --- | --- | --- | --- | --- |
| `Control` | `control` | `control` | layer | no |
| `Item` | none | `selected_row` | layer | yes |
| `Quiet` | none | the hover layer, kept | layer | no |
| `Danger` | none | none | `danger` fill | no |

A tab whose close button is hovered is an `Item` holding the hover: it lights at the hover strength, and its close button, a `Quiet` part, adds its own layer on top. The close button is one step stronger than the tab, which is what `CLOSE_HOVER_SHARE` approximates today, now for every nesting.

### 4.4 The state layers in the theme

```rust
/// How strongly the pointer lights a control, as the foreground's alpha
/// over what is under it, out of 255.
pub struct StateLayers {
    /// Under the pointer.
    pub hover: u8,
    /// Pressed.
    pub press: u8,
}
```

Defaults: hover 12 and press 22 on the dark theme, hover 72 and press 104 on the light one (section 9 says why the light theme's are stronger). `Theme::hover` goes, and a theme file's `hover` key with it.

A theme file sets them, and a role's outline, alongside its colors:

```kdl
states {
    hover 20
    press 36
}
roles {
    item { hover-outline "border" }
}
```

### 4.5 The hover target in the element tree

The store already walks the tree under the pointer for context menus and drops (`innermost element under the pointer`). Hover uses the same walk, once per frame or pointer move:

1. Find the innermost element under the pointer with a press handler, a role, or a region widget that reports parts. That is the target.
2. Every ancestor of the target that has a role is marked `holds_hover`.
3. The target's fade starts toward 1; the previous target's toward 0. Both fades are kept in the store by element id, so a quick move across rows fades each in and out once.
4. Each element draws with `theme.look(role, interaction)` in place of `draw_surface`'s `hover_fill` and `hover_border`.

A region widget (a `TabStrip` inside an element) reports which of its parts the pointer is on through its existing hit test, and gets the hover for that part only.

`Element::hover_background` and `Element::hover_border` go; `Element::role(Role)` replaces them, and an element with a press handler and no role takes `Role::Quiet`. `Element::unlit()` stays, for a field that answers the pointer with its caret.

### 4.6 Focus and selection

The focus ring stays what it is: an accent outline, drawn by the control that has the keyboard, apart from the look. A state layer never replaces it, and keyboard users never depend on hover.

Selection is a fill under the layer, so a selected row under the pointer shows both: the selection's color, lit one step. Winter's rule that list rows outline their hover becomes the `Item` role's `HoverShow::Outline` where an app wants it, not a call at each row.

## 5. Testing

- **Every role reads on every surface.** A unit test resolves each role's hover and press look over `background`, `surface`, `raised`, `selected_row`, and `accent`, in the dark and the light theme, and asserts each differs from the rest look by at least a set contrast. A theme too faint for any surface fails here, not on a user's screen.
- **Nesting lights the inner part more.** A test builds a pressable row holding a button, points at the button, and asserts the button's pixel is lighter (dark theme) or darker (light theme) than the row's, and the row's than at rest. The same with the pointer on the row: only the row lights.
- **Every widget draws through `look`.** `misty::testing` gains a check, next to `unlit_controls`, that walks a frame's described controls and fails on one whose hovered pixel is not what `theme.look` gives for its role. Widget tests that asserted `theme.hover` assert the look instead.
- **Fades are lazy.** A test that the store asks for no frame once every fade has settled, as the passive rule requires.

## 6. Migration Plan

One pass, in this order, each step leaving the tests green:

1. **Theme:** `Interaction`, `Role`, `RoleLook`, `Look`, `StateLayers`, `Theme::look`, `Frame::draw_look`, and the theme file's `states` and `roles` blocks, with their tests. `Theme::hover` stays until step 4 removes its last use.
2. **Element tree:** the hover target walk, `holds_hover`, the fades in the store, `Element::role`, and `draw_surface` drawing looks. `hover_background` and `hover_border` go; `page.rs`'s rows take roles.
3. **Widgets:** each of the forty files draws its parts through `look`: `Button`, `Stepper`, `Select`, `DropList`, `Checkbox`, and `Radio` as `Control`; `ListView`, `Menu`, `ActionMenu`, `CompletionList`, the picker's rows, `TileGrid`, `FlowList`, `DatePicker`'s days, and `TabStrip`'s tabs as `Item`; close buttons, title bar and status bar segments, `Toolbar`, `Breadcrumb`, `KeyHint`, and scroll bar tracks as `Quiet`; the window's close button as `Danger`. Their constants (`HOVER_TINT`, `HOVER_FILL_SHARE`, `CLOSE_HOVER_SHARE`) and `hover_light` go.
4. **Theme cleanup:** `Theme::hover`, `ThemeToken::Hover`, and `tab_hover_box` go once nothing reads them.
5. **Winter:** `render/theme.rs` stops deriving `misty.hover` from `menu_hover_bg` and sets the state layers instead; its ten files that light by hand (its cell-grid tabs, its own rows) move to `look`; its theme files and guide gain the `states` block. Winter's AGENTS.md hover rule changes from "take `hover_border`" to "give the element its role".

## 7. Risks

- **The cell grid is opaque.** Text drawn on the cell grid paints whole cells with solid colors; a translucent layer over a cell must be mixed into the cell's background before it is drawn, not blended on screen. `Look` gives the layer as a color, so a cell-grid widget mixes it itself (`fill.mix(layer)`); the contrast test covers the result.
- **Tuning.** Two alphas set every hover in every app. They need tuning by eye on both themes before the pass lands, with screenshots of a tab strip, a menu, a list with a selection, and a dialog's buttons.
- **Widgets with custom parts** (`TabStrip`, `TitleBar`, the picker) hold their own hit tests; each must hand the store a part id for the hover target, which is the biggest change in step 3.
- **Apps that set `theme.hover` today** lose it. Winter is the only one known; step 5 moves it.

## 8. Decisions

The owner's choices are needed on:

1. **`hover` in theme files:** drop the key (a theme file naming it gets an unknown-key warning), or read it once as a hint for the hover alpha. Recommended: drop it, as the revamp rule asks.
2. **Holding the hover:** whether an `Item` stays lit while a control inside it is hovered (recommended, as tabs do today) or goes dark so only the inner control lights.
3. **Outline or layer for rows:** whether `Item`'s built-in hover is the layer (recommended, since selection now shows through it) or Winter's outline, kept as an option either way.
4. **The press layer:** shown on every control (recommended), or only on `Control`, as `Button` does today.

## 9. As Built

The owner chose the recommendation on all four questions: the `hover` key is dropped, an `Item` stays lit while a part inside it is hovered, rows show the layer, and every control shows the press layer. Where the build departed from the proposal:

- **The light theme's layers are stronger, not fainter.** Frames blend in linear light, where a dark layer over a light surface changes it far less than a light layer over a dark one. The proposed light alphas (16 and 30) fell under the contrast test on every surface; 72 and 104 keep the light theme's hover near the old fill's contrast. The test (`test_every_role_s_hover_and_press_read_on_every_surface_of_both_themes`) holds every role to a contrast of 1.15 on the background, surface, raised, selected row, and control colors of both themes.
- **The light comes on at once and fades out.** `HoverFade` now lights the item under the pointer at once and fades only the ones it leaves, so the pointer is answered the moment it arrives; leaving the window puts every light out at once.
- **A selected control with no selected fill keeps a light.** A toggle pressed in is selected; a role with no selected fill (`Control`, `Quiet`) keeps a hover's layer for it, and the pointer adds another, so a pressed-in toggle reads at rest and lights under the pointer.
- **The keyboard's cursor row lights as the pointer would.** `ListView` and `FlowList` drew their cursor row in `hover`; it is now an `Item` at full hover. Menus, the action menu, and the picker keep treating the row under the pointer as their selection, now through `look`.
- **Fills that only borrowed `hover`** took a color of their own: progress and chart tracks, the image checkerboard, and document table headers take `control`; the code view's current line takes `cursor_line`.
- **The window's buttons and status bar segments stay square**, filling their bar edge to edge as desktops draw them; every other look takes the theme's control radius.
- **Not built:** the frame check that every widget's hovered pixel matches its role's look. `unlit_controls` still catches a control that does not light; that a widget lights the shared way is held by each widget's own pixel test, now written against `Theme::look`.

