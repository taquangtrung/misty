# Icons Design

A proposal for how an app gives misty its icons, kept for contributors; to use misty, read [getting-started.md](../getting-started.md) and the API docs.

Status: built. Section 8 records the owner's decisions, and section 9 where the build departed from the proposal.

This document proposes two things that belong together: one type every widget and element takes as an icon, and one set of named icons for the whole app, with a light and a dark version of an icon where they differ. Both change the same functions, so they should land in one pass, before 0.1.0.

## 1. The Problem

### An icon is given in five ways

| Where | What it takes today |
| --- | --- |
| `Button`, `ToolButton`, `Crumb`, `TitleBarButton`, `Toasts` | an `Svg`, by value |
| `view` buttons, cards, sidebars, figures, plots | an `&Svg` |
| `TabStrip` tabs, picker rows | a name in the widget's own `IconSet` |
| `StatusSegment` | a name (`with_icon`) or SVG bytes (`with_svg_icon`) |
| `RowContent`, `Tile`, `IconGrid`, a tab's action | a `RowIcon`: an `Svg` with a tint, or in its own colors |

What an app can do depends on the widget. A button cannot show an icon in its own colors, a tab cannot be given an `Svg`, and one of misty's own icons is written `Icon::Save.svg().clone()` in half of them.

### Every widget keeps its own set

`TabStrip`, `Picker`, and `StatusBar` each own an `IconSet`. An app with one collection of icons copies it into each of them, and again whenever it changes. An app whose icons have different artwork for a dark and a light theme also refills every set when its theme changes.

In a view app it does not work at all: the `TabStrip`, `StatusBar`, and `Picker` elements copy the set they are lent once, when they are first shown, so icons changed later never reach them.

### Two smaller gaps

- **Right-to-left windows.** Misty turns its own arrows around (`Frame::draw_own_icon`), but not the same arrow passed in by an app, since by then it is only an `Svg`.
- **Tests.** The spinner and the icons were once characters that `testing::drawn_text` listed. They are SVG documents now, and no public helper lists them.

## 2. Constraints

Beyond the rules in `AGENTS.md`:

- **One way per task.** `RowIcon`, the widgets' own sets, and `with_svg_icon` go when the new type arrives.
- **Most calls keep compiling.** Passing an `Svg`, an `&Svg`, or a name where one is taken today should still work, since five apps build on misty.
- **The theme stays plain data.** `Theme` is compared and hashed, so it holds no icons.
- **`Svg` equality keeps its meaning:** the same parsed document. Apps rely on it.
- **Names stay the app's.** An app's own extensions may name icons, and it may have promised that those names stay.

## 3. Recommendation

1. **`AnyIcon` is what every widget and element takes**, as `impl Into<AnyIcon>`: one of misty's icons, an app's `Svg`, or a name, and optionally how it is colored.
2. **The frame carries the app's `IconSet`**, as it carries the fonts. Widgets own no set; a name is looked up when it is drawn.
3. **A named icon may have a light version.** It is picked from the theme as it is drawn, so a theme change needs nothing from the app.

### Why not something else

**Taking `Icon` or `Svg` only**, the first idea, shortens the call but leaves names, tints, and the sets as they are. An app that picks its icons at run time by name would gain little.

**A shared handle in each widget** (an `Arc<IconSet>`) makes copies cheap, but an app must still hand it to every widget and hand it over again on a change.

**A lookup function the app supplies** would load icons on demand, but it runs while drawing, so the app needs a cache behind a lock or a cell to avoid parsing in every frame. A set the app adds to before drawing does the same with plain data.

**Icons in the theme** would reach every widget already, but would end `Theme` as a small value that is compared, hashed, and read from a file.

## 4. Proposed API

### 4.1 One icon type

```rust
/// An icon as a widget takes it: one of misty's, an app's SVG document,
/// or a name in the app's icon set.
#[derive(Clone, Debug, PartialEq)]
pub struct AnyIcon { /* private */ }

impl AnyIcon {
    /// The name it has in the app's set, if it is given by name.
    pub fn name(&self) -> Option<&str>;

    /// This icon in its own colors, as a file type's colored badge is.
    pub fn colored(self) -> Self;

    /// This icon in the theme color `tint`, whatever it stands beside.
    pub fn tinted(self, tint: ThemeToken) -> Self;
}

impl From<Icon> for AnyIcon {}
impl From<Svg> for AnyIcon {}
impl From<&Svg> for AnyIcon {}
impl From<&str> for AnyIcon {}
impl From<String> for AnyIcon {}
```

With neither `colored` nor `tinted`, an icon takes the color of the words it stands beside, except a named icon its set says is colored. Calls then read the same everywhere:

```rust
Button::new("Save").with_icon(Icon::Save)
icon_button(Icon::Save, "Save")
ToolButton::new("app.home").with_icon(self.logo.clone())
RowContent::plain("src").with_icon(AnyIcon::from(Icon::Folder).tinted(ThemeToken::Muted))
strip.set_icon(tab, Some("file-rust".into()))
```

### 4.2 One set for the app

```rust
impl IconSet {
    /// Names `svg` `name` in light themes, where its artwork differs from
    /// the icon of that name. Whether it is tinted stays that icon's.
    pub fn insert_light(&mut self, name: impl Into<String>, svg: Svg);

    /// This set with misty's own icons, by name, where it has none of
    /// that name.
    pub fn with_misty_icons(self) -> Self;
}

impl Frame {
    /// Takes the app's named icons for what is drawn from here on.
    pub fn set_icons(&mut self, icons: &IconSet);
}

pub trait App {
    /// The app's named icons, for every window. None unless it says so.
    fn icons(&self) -> Option<&IconSet> { None }
}
```

An `Application` calls `frame.set_icons(&self.icons)` first in `render`; a view app returns its set from `App::icons`. An app that loads icons as they are needed inserts them before it draws, once, into its one set. `IconSet` shares its contents between clones, so lending it to a frame copies nothing.

Dark or light is asked of the theme passed to the draw, through a new `Theme::is_light`: whether its background contrasts more with black than its foreground does, the rule `with_high_contrast` uses.

### 4.3 How a name is found

A name finds only what the app put in its set: the light version when the theme is light and there is one, else the icon of that name. Otherwise no icon is drawn; as today, the picker keeps the space, so its rows stay lined up.

Misty's own icons are not looked up by name unless the app asks, with `IconSet::with_misty_icons`, which adds each under its `Icon::name` where the set has no icon of that name yet. The app's artwork wins, whichever was added first. Code that knows its icon writes `Icon::Save`, which the compiler checks.

### 4.4 Turning around

An icon given as an `Icon` turns around in a right-to-left window where it points along the line, as misty's own arrows do. An `Svg` or a name never does, even a name that finds one of misty's icons: a debugger's step icons and a play button keep their direction, and an app that wants the turn passes the `Icon`.

### 4.5 Drawing and artwork

- `Frame::draw_icon(impl Into<AnyIcon>, Rect, &Theme, Rgb)` replaces today's `draw_icon` and `draw_named_icon`, and answers whether there was an icon to draw. `draw_svg` stays, for pictures that are not icons.
- `Icon::document() -> &'static [u8]` becomes public, for an app that rasterizes icons with a renderer of its own.
- `Icon::svg` stays, for places that want a picture.

### 4.6 What goes

| Goes | Use instead |
| --- | --- |
| `RowIcon::tinted(svg, token)` | `AnyIcon::from(svg).tinted(token)` |
| `RowIcon::colored(svg)` | `AnyIcon::from(svg).colored()` |
| `with_icons`, `set_icons`, `icons_mut` on widgets, `icons` on elements | `Frame::set_icons` or `App::icons` |
| `StatusSegment::with_svg_icon(bytes)` | `with_icon(svg.colored())`, with the document parsed once by the app |
| `Frame::draw_named_icon` | `Frame::draw_icon` |

## 5. Testing

- `testing::drawn_icons(&Frame)` becomes public. It lists each icon drawn, with its name (one of misty's, or one in the frame's set), whether it is a spinner, and its rectangle, in drawing order. A test that read a spinner as text moves to it.
- Each widget that takes an icon gets one test giving it all three kinds. One shared helper does it, so no widget is left behind.
- A name with a light version draws that one after the theme changes, with nothing else done: the bug of section 1.
- An `Icon` arrow turns around in a right-to-left window; the same arrow as an `Svg` and as a name does not.
- `testing::missing_icons(&Frame)` lists each name that was asked for and not found, so an app's test can assert there are none.
- An app's icon wins over misty's of the same name, whichever was added first, and a name found nowhere draws nothing and is listed as missing.

Saving a `Snapshot` as a PNG is useful but separate, and is left out here.

## 6. Migration Plan

Each step builds and passes on its own:

1. Add `AnyIcon`, `Theme::is_light`, `IconSet::insert_light` and `with_misty_icons`, `Frame::set_icons`, `App::icons`, and the lookup. Make `drawn_icons` and `Icon::document` public, and add `missing_icons`.
2. Move the widgets, then the elements, to `impl Into<AnyIcon>`, and take out what section 4.6 lists.
3. Move the examples and guides, and add the new words to the vocabulary in `AGENTS.md`.
4. Build the apps against the checkout and fix what breaks.

What changes in an app for step 4 depends on how it gives its icons:

| An app that | What changes |
| --- | --- |
| fills a set for each widget | one set in place of several, given through `App::icons` or `Frame::set_icons` |
| builds `RowIcon`s | `AnyIcon` in their place |
| calls `draw_named_icon` or `with_svg_icon` | the calls section 4.6 names |
| passes an `Svg` | nothing |

## 7. Risks

- **Inference.** `with_icon(x.into())` stops compiling where the parameter becomes generic, since the target type is no longer known. The fix is to drop the `.into()`, and the compiler points at each place.
- **Names fail quietly.** A misspelled name draws nothing, as today. `missing_icons` gives a test for it.
- **Growing misty's icons later.** In an app that asked for misty's icons by name, a new one can start answering a name the app left empty. Other apps are not affected.

## 8. Decisions

The owner decided:

1. **The type's name** is `AnyIcon`, since `Icon` is misty's own set and `Source` already means what feeds a list or a picker.
2. **No falling back to misty's icons by name.** The first proposal had it. It would let a misty release change what an app shows, and a typo show the wrong icon, so the app asks for it instead (section 4.3).
3. **Light versions live in the set**, so an app cannot forget to swap icons when its theme changes.
4. **Seven more icons land in the same pass:** `checklist`, `circle-filled`, `circle-outline`, `play-circle`, `stop-circle`, `pulse`, and `color-mode`, all from the Frost core set. An icon for a project stays out, since it means something different in each app.

## 9. As Built

- **`AnyIcon::name`** was added once an app was compiled against the build: an app that loads the icons its picker's rows name just before they are drawn has to read the names back.
- **Fields holding an icon are `AnyIcon`s**, not `impl Into`: `GutterMark::icon`, `Tile::icon`, `Row::icon`, and `Action::button`. An app that sets one writes `.into()`. `TabStrip::set_icon` takes an `Option<AnyIcon>` for the same reason.
- **`Mark` and `OhlcIcons` are no longer `Copy`**, and `OhlcIcons` has no lifetime. It is built with a method for each price (`OhlcIcons::new().high(icon)`), since five fields each needed `.into()`.
- **`IconSet::get_light`** was added once an app used the build: without it, an app's test could not tell that an icon has a light version.
- **A new icon replaces its light version too.** `IconSet::insert` drops the light version of the icon it replaces, so an old one is never left beside new artwork; `insert_light` is called after it.
- **A lazily parsed `Svg`** (`&LazyLock<Svg>`) no longer turns into an `&Svg` by itself where a parameter is generic: write `&*ICON`.
