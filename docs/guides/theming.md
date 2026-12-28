# Theming

A `Theme` holds everything about how an app looks: its colors, the shape of its controls, how words are stressed, the font of its labels, and the words misty's widgets show. Widgets take all of it from the theme, so changing the theme changes every widget at once.

## Follow the system

The simplest good choice is to look as the desktop asks: light or dark, its accent color, and high contrast. `follow_appearance` is called as the app starts and whenever the user changes their settings:

```rust
use misty::view::text;
use misty::{App, Appearance, Element, Theme, WindowId};

struct Notes {
    theme: Theme,
}

impl App for Notes {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        text("No notes yet").into()
    }

    fn follow_appearance(&mut self, appearance: Appearance) {
        self.theme = appearance.theme();
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}
```

## Change a built-in theme

`Theme::dark()` and `Theme::light()` are plain values with public fields. Start from one and change what is yours:

```rust
use misty::{Rgb, Shape, Theme};

let mut theme = Theme::dark();
theme.accent = Rgb::new(0xff, 0x9e, 0x64);
theme.shape = Shape {
    control_radius: 2,
    ..Shape::MODERN
};
theme.strings.close = "Schließen".into();
```

`accent` marks focus and links, `background` and `foreground` are the window and its text, `surface` and `raised` lie above the background (panels, popups), and `muted` is for text that matters less. Each field's documentation says where it shows. `theme.with_grid_look()` gives the square, terminal-like look instead, and `theme.with_high_contrast()` raises the contrast of any theme.

## Theme files

With the `kdl` feature a theme can be a file your users edit. It names only what differs from its base:

```rust
use misty::Theme;

let theme = Theme::from_kdl(
    r##"
    base "dark"
    colors {
        accent "#ff9e64"
        background "#101418"
    }
    strings {
        close "Schließen"
    }
    "##,
)
.expect("a valid theme file");
assert_eq!(theme.accent, misty::Rgb::new(0xff, 0x9e, 0x64));

// A mistake names the place and what was expected.
let error = Theme::from_kdl(r#"colors { accent "orange" }"#).unwrap_err();
assert!(error.to_string().starts_with("colors.accent"));
```

`Theme::from_kdl` documents the whole format. Show the error to the user and keep the theme you had; it is written to be read.

## Color in your own elements

Name a color by its token, never by its value, and the element follows every theme:

```rust
use misty::view::{Text, text};
use misty::ThemeToken;

fn status(failed: bool) -> Text<'static> {
    let (word, token) = match failed {
        true => ("Failed", ThemeToken::Danger),
        false => ("Done", ThemeToken::Muted),
    };
    text(word).color(token)
}
```

A widget that draws itself asks `theme.look(role, interaction)` for its fill, outline, and ink; see [Writing your own widget](writing-a-widget.md).

## Check it

Two mistakes are easy to miss by eye, and `misty::testing` finds both: `unlit_controls` lists controls that do not light up under the pointer, and `undimmed_selection` says whether a selection stays bright in a pane without the keyboard. See [Testing an app](testing.md).
