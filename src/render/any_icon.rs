//! What a widget takes as an icon, [`AnyIcon`], and the app's icons by
//! name, [`IconSet`].

use std::collections::HashMap;
use std::sync::Arc;

use super::super::base::theme::ThemeToken;
use super::icon::Icon;
use super::image::{ImageError, Svg};

// ========================================================================
// Data Structures
// ========================================================================

/// An icon as every widget takes it: one of misty's ([`Icon`]), an app's
/// own [`Svg`], or a name in the app's [`IconSet`]. Each turns into one
/// where a widget asks for it, so `with_icon(Icon::Save)`,
/// `with_icon(svg)`, and `with_icon("file-rust")` all work.
///
/// It is drawn in the color of the words it stands beside, unless it is
/// [`colored`](Self::colored) or [`tinted`](Self::tinted), or its set says
/// it is colored. One of misty's that points along the line, such as
/// [`Icon::ArrowLeft`], turns around in a window laid out from right to
/// left; an [`Svg`] and a name never do.
///
/// ```
/// use misty::widgets::RowContent;
/// use misty::{AnyIcon, Icon, ThemeToken};
///
/// let folder = AnyIcon::from(Icon::Folder).tinted(ThemeToken::Accent);
/// let row = RowContent::plain("src").with_icon(folder);
/// # let _ = row;
/// ```
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnyIcon {
    /// The colors it is drawn in.
    pub(crate) paint: IconPaint,
    /// Where its artwork is.
    pub(crate) source: IconSource,
}

/// The colors an [`AnyIcon`] is drawn in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IconPaint {
    /// Those of the words beside it, or its own where its set says so.
    Beside,
    /// Its own.
    Colored,
    /// One theme color.
    Tinted(ThemeToken),
}

/// Where the artwork of an [`AnyIcon`] is.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum IconSource {
    /// The app's icon of this name.
    Named(Arc<str>),
    /// One of misty's.
    Own(Icon),
    /// The app's document.
    Svg(Svg),
}

/// An app's SVG icons by name, one set for the whole app: a view app gives
/// it from [`App::icons`](crate::App::icons), an
/// [`Application`](crate::Application) with
/// [`Frame::set_icons`](crate::Frame::set_icons). An icon may look
/// different in light themes ([`IconSet::insert_light`]); which one is
/// drawn follows the theme. Clones share the icons until one is changed.
#[derive(Clone, Debug, Default)]
pub struct IconSet {
    /// The icons.
    icons: Arc<HashMap<String, NamedIcon>>,
}

/// An icon of an [`IconSet`].
#[derive(Clone, Debug)]
struct NamedIcon {
    /// Whether it is drawn in its own colors rather than tinted.
    colored: bool,
    /// The document in light themes, where it differs.
    light: Option<Svg>,
    /// The document.
    svg: Svg,
}

// ========================================================================
// AnyIcon Implementations
// ========================================================================

impl AnyIcon {
    /// Misty's `icon`, where one is kept in a `static`.
    pub(crate) const fn own(icon: Icon) -> Self {
        Self {
            paint: IconPaint::Beside,
            source: IconSource::Own(icon),
        }
    }

    /// The name it has in the app's [`IconSet`], for an app that puts an
    /// icon in once something shows it; `None` for an [`Icon`] and an
    /// [`Svg`].
    pub fn name(&self) -> Option<&str> {
        match &self.source {
            IconSource::Named(name) => Some(name),
            IconSource::Own(_) | IconSource::Svg(_) => None,
        }
    }

    /// This icon in its own colors, as a file type's colored badge is.
    pub fn colored(self) -> Self {
        Self {
            paint: IconPaint::Colored,
            ..self
        }
    }

    /// This icon in the theme color `tint`, whatever it stands beside.
    pub fn tinted(self, tint: ThemeToken) -> Self {
        Self {
            paint: IconPaint::Tinted(tint),
            ..self
        }
    }
}

impl From<&AnyIcon> for AnyIcon {
    fn from(icon: &AnyIcon) -> Self {
        icon.clone()
    }
}

impl From<Icon> for AnyIcon {
    fn from(icon: Icon) -> Self {
        Self::own(icon)
    }
}

impl From<Svg> for AnyIcon {
    fn from(svg: Svg) -> Self {
        Self {
            paint: IconPaint::Beside,
            source: IconSource::Svg(svg),
        }
    }
}

impl From<&Svg> for AnyIcon {
    fn from(svg: &Svg) -> Self {
        Self::from(svg.clone())
    }
}

impl From<&str> for AnyIcon {
    /// The icon named `name` in the app's [`IconSet`].
    fn from(name: &str) -> Self {
        Self {
            paint: IconPaint::Beside,
            source: IconSource::Named(name.into()),
        }
    }
}

impl From<String> for AnyIcon {
    /// The icon named `name` in the app's [`IconSet`].
    fn from(name: String) -> Self {
        Self::from(name.as_str())
    }
}

// ========================================================================
// IconSet Implementations
// ========================================================================

impl IconSet {
    /// No icons.
    pub fn new() -> Self {
        Self::default()
    }

    /// This set with the SVG document in `data` named `name`, replacing
    /// any icon of that name.
    pub fn with(mut self, name: impl Into<String>, data: &[u8]) -> Result<Self, ImageError> {
        self.insert(name, Svg::parse(data)?);
        Ok(self)
    }

    /// This set with misty's own icons too, each by its [`Icon::name`]
    /// where the set has none of that name: for an app whose icons are
    /// named in its data, as by an extension. Code that knows which icon it
    /// wants gives the [`Icon`] itself. A later misty adds icons, and so
    /// names.
    pub fn with_misty_icons(mut self) -> Self {
        let icons = Arc::make_mut(&mut self.icons);
        for icon in Icon::ALL {
            let named = || NamedIcon {
                colored: false,
                light: None,
                svg: icon.svg().clone(),
            };
            icons.entry(icon.name().to_owned()).or_insert_with(named);
        }
        self
    }

    /// Names `svg` `name`, replacing any icon of that name, its light
    /// version too. Widgets draw it tinted in their text's color, as a
    /// one-color icon is.
    pub fn insert(&mut self, name: impl Into<String>, svg: Svg) {
        self.put(name.into(), svg, false);
    }

    /// Names `svg` `name`, replacing any icon of that name, its light
    /// version too, drawn in its own colors: a file type's colored badge.
    /// A color chosen where the icon is used ([`AnyIcon::colored`],
    /// [`AnyIcon::tinted`]) wins over what the set says.
    pub fn insert_colored(&mut self, name: impl Into<String>, svg: Svg) {
        self.put(name.into(), svg, true);
    }

    /// Draws `svg` for the icon named `name` while the theme is light
    /// ([`Theme::is_light`](crate::Theme::is_light)), tinted or not as that
    /// icon is: call it after the icon itself is put in. With no icon of
    /// that name, `svg` is it in every theme, tinted.
    pub fn insert_light(&mut self, name: impl Into<String>, svg: Svg) {
        let icons = Arc::make_mut(&mut self.icons);
        let icon = icons.entry(name.into()).or_insert_with(|| NamedIcon {
            colored: false,
            light: None,
            svg: svg.clone(),
        });
        icon.light = Some(svg);
    }

    /// Whether the icon named `name` is drawn in its own colors.
    pub fn is_colored(&self, name: &str) -> bool {
        self.icons.get(name).is_some_and(|icon| icon.colored)
    }

    /// The icon named `name`, as it is in dark themes.
    pub fn get(&self, name: &str) -> Option<&Svg> {
        self.icons.get(name).map(|icon| &icon.svg)
    }

    /// The light version of the icon named `name`; `None` when it has none
    /// of its own ([`IconSet::insert_light`]).
    pub fn get_light(&self, name: &str) -> Option<&Svg> {
        self.icons.get(name)?.light.as_ref()
    }

    /// The icon named `name` as it is in a light theme, or in a dark one.
    pub(crate) fn get_in(&self, name: &str, is_light: bool) -> Option<&Svg> {
        let light = self.get_light(name).filter(|_| is_light);
        light.or_else(|| self.get(name))
    }

    /// The first name, in order, that `svg` has in the set.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn name_of(&self, svg: &Svg) -> Option<&str> {
        let shows = |icon: &NamedIcon| icon.svg == *svg || icon.light.as_ref() == Some(svg);
        let named = self.icons.iter().filter(|(_, icon)| shows(icon));
        named.map(|(name, _)| name.as_str()).min()
    }

    /// Names `svg` `name`, in its own colors when `colored`.
    fn put(&mut self, name: String, svg: Svg, colored: bool) {
        let icon = NamedIcon {
            colored,
            light: None,
            svg,
        };
        Arc::make_mut(&mut self.icons).insert(name, icon);
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// A document, each parse of which is an icon of its own.
    fn svg() -> Svg {
        Svg::parse(b"<svg xmlns='http://www.w3.org/2000/svg' width='1' height='1'/>")
            .expect("an svg")
    }

    #[test]
    fn test_an_icon_put_in_again_loses_its_colors_and_its_light_version() {
        let (dark, light) = (svg(), svg());
        let mut icons = IconSet::new();
        icons.insert_colored("rust", svg());
        icons.insert_light("rust", light.clone());
        assert!(icons.is_colored("rust"), "a light version keeps the colors");
        assert_eq!(icons.get_in("rust", true), Some(&light));
        icons.insert("rust", dark.clone());
        assert!(!icons.is_colored("rust"), "replaced by a plain icon");
        assert_eq!(icons.get_light("rust"), None);
        assert_eq!(icons.get_in("rust", true), Some(&dark));
        assert!(!icons.is_colored("missing"));
    }

    #[test]
    fn test_the_apps_icon_wins_over_mistys_whichever_came_first() {
        let own = svg();
        let mut before = IconSet::new();
        before.insert("save", own.clone());
        let before = before.with_misty_icons();
        assert_eq!(before.get("save"), Some(&own));
        assert_eq!(before.get("folder"), Some(Icon::Folder.svg()));
        let mut after = IconSet::new().with_misty_icons();
        after.insert("save", own.clone());
        assert_eq!(after.get("save"), Some(&own));
    }

    #[test]
    fn test_changing_a_set_leaves_its_clones_as_they_were() {
        let mut icons = IconSet::new();
        icons.insert("logo", svg());
        let lent = icons.clone();
        icons.insert("extra", svg());
        assert!(icons.get("extra").is_some());
        assert!(lent.get("extra").is_none());
    }
}
