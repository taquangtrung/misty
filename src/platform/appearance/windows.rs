//! The accessibility settings of Windows that winit does not report.

use std::ffi::c_void;
use std::mem;

use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
};
use windows_sys::core::BOOL;

use super::super::super::base::appearance::Appearance;

// ========================================================================
// Functions
// ========================================================================

/// `appearance` with high contrast and less motion as Windows' settings
/// have them now; what Windows does not answer is left as it was.
pub(crate) fn refresh(appearance: Appearance) -> Appearance {
    Appearance {
        high_contrast: high_contrast().unwrap_or(appearance.high_contrast),
        reduced_motion: animates().map_or(appearance.reduced_motion, |on| !on),
        ..appearance
    }
}

/// Whether a contrast theme is on.
fn high_contrast() -> Option<bool> {
    let size = mem::size_of::<HIGHCONTRASTW>() as u32;
    let mut contrast = HIGHCONTRASTW {
        cbSize: size,
        ..HIGHCONTRASTW::default()
    };
    let out = (&raw mut contrast).cast::<c_void>();
    // SAFETY: this query takes the size of a `HIGHCONTRASTW` and a pointer
    // to one with its size filled in, which `contrast` is; it is written to
    // only during the call, and the string it points to is never read.
    #[allow(unsafe_code)]
    let answered = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, out, 0) };
    (answered != 0).then_some(contrast.dwFlags & HCF_HIGHCONTRASTON != 0)
}

/// Whether windows animate what they show.
fn animates() -> Option<bool> {
    let mut on: BOOL = 0;
    let out = (&raw mut on).cast::<c_void>();
    // SAFETY: this query takes a pointer to a `BOOL`, which `on` is, and
    // writes to it only during the call.
    #[allow(unsafe_code)]
    let answered = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, out, 0) };
    (answered != 0).then_some(on != 0)
}
