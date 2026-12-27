//! How a control shows what it is doing: its [`Role`], its [`Interaction`]
//! state, and the [`Look`] a [`Theme`] gives the two.
//!
//! Hover and press are state layers: the foreground at a low alpha
//! ([`StateLayers`]) laid over whatever is under the control. A layer reads
//! on any surface, and layers stack, so a control inside a lit container
//! comes out one step stronger than the container. Selection is a fill
//! under the layer, so a selected row under the pointer shows both.

use super::box_style::{Border, BoxStyle};
use super::color::{Rgb, Rgba};
use super::theme::{Theme, ThemeToken};

// ========================================================================
// Constants
// ========================================================================

/// The hover and press layers' alphas over the dark theme's surfaces.
const DARK_HOVER_ALPHA: u8 = 12;
const DARK_PRESS_ALPHA: u8 = 22;

/// The hover and press layers' alphas over the light theme's surfaces,
/// stronger: layers blend in linear light, where a dark layer over a light
/// surface changes it far less than a light one over a dark surface.
const LIGHT_HOVER_ALPHA: u8 = 72;
const LIGHT_PRESS_ALPHA: u8 = 104;

/// The stripe's alpha over every other row of a striped list, in the dark
/// and the light theme: under half a hover, so a lit row still stands out
/// from a striped one.
const DARK_STRIPE_ALPHA: u8 = 5;
const LIGHT_STRIPE_ALPHA: u8 = 32;

// ========================================================================
// Data Structures
// ========================================================================

/// What a control is doing, for the theme to choose its [`Look`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Interaction {
    /// It takes no input.
    pub disabled: bool,
    /// A control inside it is the one under the pointer.
    pub holds_hover: bool,
    /// How lit by the pointer it is, from 0 (not) to 1 (fully), as its
    /// hover fade stands: the control under the pointer, or one holding it.
    pub hover: f32,
    /// The pointer is pressed on it.
    pub pressed: bool,
    /// It is the selected item of its list, or a toggle that is on.
    pub selected: bool,
}

/// What kind of control a [`Look`] is for.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum Role {
    /// A push button, a stepper's buttons, a select's face: a shape at
    /// rest, filled with [`Theme::control`].
    Control,
    /// A control that destroys something, such as a window's close
    /// button: [`Theme::danger`] under the pointer, its ink
    /// [`Theme::on_danger`].
    Danger,
    /// A row of a list, a menu item, a tab, a tile: no fill at rest,
    /// [`Theme::selected_row`] when selected, and lit while a control
    /// inside it is under the pointer.
    Item,
    /// An icon button, a close cross, a bar's segment: nothing at rest,
    /// lit only under the pointer.
    Quiet,
}

/// How a role shows the pointer over it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum HoverShow {
    /// A fill of its own in place of a layer, with its text and icons in
    /// `ink`: a destructive control's red.
    Fill {
        /// The fill under the pointer.
        fill: ThemeToken,
        /// The color of its text and icons while lit.
        ink: ThemeToken,
    },
    /// The state layer over its fill.
    Layer,
    /// The state layer, and an outline in this color.
    LayerAndOutline(ThemeToken),
    /// An outline in this color and no layer, for a list whose selected
    /// fill must not change under the pointer.
    Outline(ThemeToken),
}

/// How one [`Role`] looks in each state: data a theme holds and a theme
/// file can change.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RoleLook {
    /// How it shows the pointer over it.
    pub hover: HoverShow,
    /// Whether it lights while a control inside it is under the pointer.
    pub lit_while_holding: bool,
    /// Its fill at rest, or `None` for none.
    pub rest: Option<ThemeToken>,
    /// Its fill while selected, or `None` for its resting fill.
    pub selected: Option<ThemeToken>,
}

/// The look of each [`Role`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Roles {
    /// See [`Role::Control`].
    pub control: RoleLook,
    /// See [`Role::Danger`].
    pub danger: RoleLook,
    /// See [`Role::Item`].
    pub item: RoleLook,
    /// See [`Role::Quiet`].
    pub quiet: RoleLook,
}

/// How strongly the pointer lights a control: the foreground's alpha, out
/// of 255, laid over what is under it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct StateLayers {
    /// Under the pointer, or holding a control that is.
    pub hover: u8,
    /// Pressed.
    pub press: u8,
    /// Every other row of a striped list or table, at rest.
    pub stripe: u8,
}

/// How to draw a control in one state, as [`Theme::look`] resolves it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Its outline, if its state draws one.
    pub border: Option<Border>,
    /// Its corner radius, in pixels, from the theme's shape.
    pub corner_radius: f32,
    /// Its own fill under any layer: [`Theme::control`] at rest for a
    /// button, [`Theme::selected_row`] for a selected item; `None` for none.
    pub fill: Option<Rgb>,
    /// The color of its text and icons.
    pub ink: Rgb,
    /// The state layer over the fill; `None` at rest.
    pub layer: Option<Rgba>,
}

// ========================================================================
// Roles Implementations
// ========================================================================

impl Roles {
    /// The built-in looks: a button filled with the control color, rows
    /// filled when selected, quiet parts lit only under the pointer, and a
    /// destructive control red; every one lit by the state layer.
    pub const STANDARD: Self = Self {
        control: RoleLook {
            hover: HoverShow::Layer,
            lit_while_holding: false,
            rest: Some(ThemeToken::Control),
            selected: None,
        },
        danger: RoleLook {
            hover: HoverShow::Fill {
                fill: ThemeToken::Danger,
                ink: ThemeToken::OnDanger,
            },
            lit_while_holding: false,
            rest: None,
            selected: None,
        },
        item: RoleLook {
            hover: HoverShow::Layer,
            lit_while_holding: true,
            rest: None,
            selected: Some(ThemeToken::SelectedRow),
        },
        quiet: RoleLook {
            hover: HoverShow::Layer,
            lit_while_holding: false,
            rest: None,
            selected: None,
        },
    };

    /// The look of `role`.
    pub fn of(&self, role: Role) -> &RoleLook {
        match role {
            Role::Control => &self.control,
            Role::Danger => &self.danger,
            Role::Item => &self.item,
            Role::Quiet => &self.quiet,
        }
    }

    /// The look of `role`, to change.
    pub fn of_mut(&mut self, role: Role) -> &mut RoleLook {
        match role {
            Role::Control => &mut self.control,
            Role::Danger => &mut self.danger,
            Role::Item => &mut self.item,
            Role::Quiet => &mut self.quiet,
        }
    }
}

// ========================================================================
// StateLayers Implementations
// ========================================================================

impl StateLayers {
    /// The layers over a dark theme's surfaces.
    pub const DARK: Self = Self {
        hover: DARK_HOVER_ALPHA,
        press: DARK_PRESS_ALPHA,
        stripe: DARK_STRIPE_ALPHA,
    };

    /// The layers over a light theme's surfaces.
    pub const LIGHT: Self = Self {
        hover: LIGHT_HOVER_ALPHA,
        press: LIGHT_PRESS_ALPHA,
        stripe: LIGHT_STRIPE_ALPHA,
    };
}

// ========================================================================
// Look Implementations
// ========================================================================

impl Look {
    /// The opaque color the look's fill and layer make over `base`, the
    /// surface it is drawn on, blended as a frame blends: what a cell grid
    /// paints a lit cell with, and what a test expects under the look.
    pub fn over(&self, base: Rgb) -> Rgb {
        let filled = self.fill.unwrap_or(base);
        self.layer.map_or(filled, |layer| layer.over(filled))
    }

    /// The look as a box to draw: its fill with its layer laid over it,
    /// on `base`, the surface under it.
    pub fn box_over(&self, base: Rgb) -> BoxStyle {
        let fill = match (self.fill, self.layer) {
            (_, Some(_)) => Rgba::from(self.over(base)),
            (Some(fill), None) => Rgba::from(fill),
            (None, None) => Rgba::new(0, 0, 0, 0),
        };
        BoxStyle {
            border: self.border,
            corner_radius: self.corner_radius,
            fill,
            shadow: None,
        }
    }

    /// Whether drawing the look paints anything: a fill, a layer, or an
    /// outline.
    pub fn paints(&self) -> bool {
        self.fill.is_some() || self.layer.is_some() || self.border.is_some()
    }
}

// ========================================================================
// Theme Implementations
// ========================================================================

impl Theme {
    /// The look of a control of `role` in `state`, on a display scaled by
    /// `scale_factor`.
    pub fn look(&self, role: Role, state: Interaction, scale_factor: f64) -> Look {
        let look = self.roles.of(role);
        let fill = match state.selected {
            true => look.selected.or(look.rest),
            false => look.rest,
        }
        .map(|token| self.color(token));
        let mut resolved = Look {
            border: None,
            corner_radius: f32::from(self.shape.control_radius) * scale_factor as f32,
            fill,
            ink: match state.disabled {
                true => self.muted,
                false => self.foreground,
            },
            layer: None,
        };
        if state.disabled {
            return resolved;
        }
        let lit = match state.holds_hover {
            true if look.lit_while_holding => 1.0,
            true => 0.0,
            false => state.hover.clamp(0.0, 1.0),
        };
        // A selected control whose role has no fill for it (a toggle
        // pressed in) keeps a hover's light, and the pointer adds to it.
        let kept = match state.selected && look.selected.is_none() {
            true => f32::from(self.states.hover),
            false => 0.0,
        };
        let alpha = match state.pressed {
            true => f32::from(self.states.press) + kept,
            false => f32::from(self.states.hover) * lit + kept,
        };
        let shown = state.pressed || lit > 0.0;
        match look.hover {
            HoverShow::Fill { fill, ink } if shown => {
                resolved.fill = Some(self.color(fill));
                resolved.ink = self.color(ink);
            }
            HoverShow::Fill { .. } => {}
            HoverShow::Layer => resolved.layer = self.layer(alpha),
            HoverShow::LayerAndOutline(outline) => {
                resolved.layer = self.layer(alpha);
                resolved.border = shown.then(|| self.outline(outline, scale_factor));
            }
            HoverShow::Outline(outline) => {
                resolved.border = shown.then(|| self.outline(outline, scale_factor));
            }
        }
        resolved
    }

    /// The layer over every other row of a striped list, or `None` when
    /// the theme's [`StateLayers::stripe`] is 0.
    pub(crate) fn stripe_layer(&self) -> Option<Rgba> {
        self.layer(f32::from(self.states.stripe))
    }

    /// The foreground at `alpha` out of 255, or `None` when it would not
    /// show.
    fn layer(&self, alpha: f32) -> Option<Rgba> {
        let alpha = alpha.round().clamp(0.0, 255.0) as u8;
        (alpha > 0).then(|| self.foreground.with_alpha(alpha))
    }

    /// A hairline outline in the color `token` names.
    fn outline(&self, token: ThemeToken, scale_factor: f64) -> Border {
        Border {
            color: Rgba::from(self.color(token)),
            width: (scale_factor as f32).round().max(1.0),
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The least contrast a lit control keeps from the same control at
    /// rest, on every surface: enough to see, as WCAG counts contrast.
    const LEAST_LIT_CONTRAST: f32 = 1.15;

    fn hovered() -> Interaction {
        Interaction {
            hover: 1.0,
            ..Interaction::default()
        }
    }

    /// The surfaces a control may sit on in `theme`.
    fn surfaces(theme: &Theme) -> [(&'static str, Rgb); 5] {
        [
            ("background", theme.background),
            ("surface", theme.surface),
            ("raised", theme.raised),
            ("selected row", theme.selected_row),
            ("control", theme.control),
        ]
    }

    #[test]
    fn test_every_role_s_hover_and_press_read_on_every_surface_of_every_theme() {
        let pressed = Interaction {
            pressed: true,
            ..Interaction::default()
        };
        for theme in [
            Theme::dark(),
            Theme::light(),
            Theme::dark().with_high_contrast(),
            Theme::light().with_high_contrast(),
        ] {
            for role in [Role::Control, Role::Item, Role::Quiet, Role::Danger] {
                let rest = theme.look(role, Interaction::default(), 1.0);
                for (state, interaction) in [("hovered", hovered()), ("pressed", pressed)] {
                    let lit = theme.look(role, interaction, 1.0);
                    for (name, base) in surfaces(&theme) {
                        let contrast = lit.over(base).contrast(rest.over(base));
                        assert!(
                            contrast >= LEAST_LIT_CONTRAST,
                            "{role:?} {state} on {name}: contrast {contrast}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_a_control_inside_a_lit_item_comes_out_a_step_stronger() {
        let theme = Theme::dark();
        let holding = Interaction {
            holds_hover: true,
            ..Interaction::default()
        };
        let item = theme.look(Role::Item, holding, 1.0);
        let inner = theme.look(Role::Quiet, hovered(), 1.0);
        let base = theme.background;
        let row = item.over(base);
        let button = inner.over(row);
        assert!(row.contrast(base) >= LEAST_LIT_CONTRAST, "the row lights");
        assert!(
            button.contrast(row) >= LEAST_LIT_CONTRAST,
            "the button lights over it"
        );
    }

    #[test]
    fn test_a_container_that_does_not_light_while_holding_stays_at_rest() {
        let theme = Theme::dark();
        let holding = Interaction {
            holds_hover: true,
            hover: 1.0,
            ..Interaction::default()
        };
        let look = theme.look(Role::Control, holding, 1.0);
        assert_eq!(look, theme.look(Role::Control, Interaction::default(), 1.0));
    }

    #[test]
    fn test_selection_stays_under_the_hover_layer() {
        let theme = Theme::dark();
        let selected = Interaction {
            selected: true,
            hover: 1.0,
            ..Interaction::default()
        };
        let look = theme.look(Role::Item, selected, 1.0);
        assert_eq!(look.fill, Some(theme.selected_row));
        assert!(look.layer.is_some(), "and lit over it");
    }

    #[test]
    fn test_a_toggle_pressed_in_stays_lit_and_lights_more_under_the_pointer() {
        let theme = Theme::dark();
        let on = Interaction {
            selected: true,
            ..Interaction::default()
        };
        let on_hovered = Interaction { hover: 1.0, ..on };
        let base = theme.background;
        let rest = theme
            .look(Role::Quiet, Interaction::default(), 1.0)
            .over(base);
        let kept = theme.look(Role::Quiet, on, 1.0).over(base);
        let lit = theme.look(Role::Quiet, on_hovered, 1.0).over(base);
        assert!(
            kept.contrast(rest) >= LEAST_LIT_CONTRAST,
            "on reads at rest"
        );
        assert!(
            lit.contrast(kept) >= LEAST_LIT_CONTRAST,
            "and lights under the pointer"
        );
    }

    #[test]
    fn test_a_disabled_control_never_lights_and_mutes_its_ink() {
        let theme = Theme::dark();
        let disabled = Interaction {
            disabled: true,
            hover: 1.0,
            pressed: true,
            ..Interaction::default()
        };
        let look = theme.look(Role::Control, disabled, 1.0);
        assert_eq!(look.layer, None);
        assert_eq!(look.ink, theme.muted);
    }

    #[test]
    fn test_a_lit_danger_control_fills_red_with_its_own_ink() {
        let theme = Theme::dark();
        let look = theme.look(Role::Danger, hovered(), 1.0);
        assert_eq!(look.fill, Some(theme.danger));
        assert_eq!(look.ink, theme.on_danger);
        assert!(
            !theme
                .look(Role::Danger, Interaction::default(), 1.0)
                .paints()
        );
    }

    #[test]
    fn test_the_fade_scales_the_layer() {
        let theme = Theme::dark();
        let half = Interaction {
            hover: 0.5,
            ..Interaction::default()
        };
        let half = theme.look(Role::Quiet, half, 1.0).layer.expect("lit");
        let full = theme.look(Role::Quiet, hovered(), 1.0).layer.expect("lit");
        assert!(half.a < full.a, "{} under {}", half.a, full.a);
    }
}
