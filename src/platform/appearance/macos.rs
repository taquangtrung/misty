//! The accessibility settings of macOS that winit does not report.

use objc2_app_kit::NSWorkspace;

use super::super::super::base::appearance::Appearance;

// ========================================================================
// Functions
// ========================================================================

/// `appearance` with high contrast and less motion as System Settings has
/// them now.
pub(crate) fn refresh(appearance: Appearance) -> Appearance {
    let workspace = NSWorkspace::sharedWorkspace();
    Appearance {
        high_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
        reduced_motion: workspace.accessibilityDisplayShouldReduceMotion(),
        ..appearance
    }
}
