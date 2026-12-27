//! How far a wheel or touchpad scrolled. A device tells where each of its
//! axes is now, so a step is how far that is from where it last was.

use std::collections::HashMap;

use x11rb::protocol::xinput::{
    ConnectionExt, Device, DeviceClassData, DeviceId, Fp3232, MotionEvent, ScrollType, XIDeviceInfo,
};

use super::super::{SystemError, WheelDelta};
use super::server::Server;

// ========================================================================
// Constants
// ========================================================================

/// The parts the fraction of an axis is counted in: one more than fit in
/// 32 bits.
const FRACTION: f64 = 4_294_967_296.0;

// ========================================================================
// Data Structures
// ========================================================================

/// The axes every device scrolls along.
#[derive(Debug, Default)]
pub(super) struct ScrollAxes(HashMap<DeviceId, Vec<Axis>>);

/// One axis a device scrolls along.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Axis {
    /// How far it goes for one notch of a wheel.
    increment: f64,
    is_horizontal: bool,
    /// Its number among the device's axes.
    number: u16,
    /// Where it last was.
    position: f64,
}

// ========================================================================
// ScrollAxes Implementations
// ========================================================================

impl ScrollAxes {
    /// Takes the axes there are now, each from where it is: what scrolled
    /// elsewhere since is not for this app.
    pub(super) fn read(&mut self, server: &Server) -> Result<(), SystemError> {
        let devices = server.connection.xinput_xi_query_device(Device::ALL)?;
        let devices = devices.reply()?.infos;
        self.0 = devices
            .iter()
            .map(|device| (device.deviceid, axes_of(device)))
            .collect();
        Ok(())
    }

    /// How far the device behind `event` scrolled, if it did.
    pub(super) fn follow(&mut self, event: &MotionEvent) -> Option<WheelDelta> {
        let axes = self.0.get_mut(&event.sourceid)?;
        let (across, down) = moved(axes, &event.valuator_mask, &event.axisvalues);
        (across != 0.0 || down != 0.0).then(|| WheelDelta::Lines(-across as f32, -down as f32))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The axes `device` scrolls along.
fn axes_of(device: &XIDeviceInfo) -> Vec<Axis> {
    let position_of = |number: u16| {
        device.classes.iter().find_map(|class| match &class.data {
            DeviceClassData::Valuator(axis) if axis.number == number => Some(number_of(axis.value)),
            _ => None,
        })
    };
    device
        .classes
        .iter()
        .filter_map(|class| match &class.data {
            DeviceClassData::Scroll(axis) => Some(Axis {
                increment: number_of(axis.increment),
                is_horizontal: axis.scroll_type == ScrollType::HORIZONTAL,
                number: axis.number,
                position: position_of(axis.number)?,
            }),
            _ => None,
        })
        .filter(|axis| axis.increment != 0.0)
        .collect()
}

/// Moves `axes` to `values`, those of the axes whose bits are set in `mask`,
/// and says how many notches right and down that was.
fn moved(axes: &mut [Axis], mask: &[u32], values: &[Fp3232]) -> (f64, f64) {
    let told = (0_u16..)
        .zip(
            mask.iter()
                .flat_map(|bits| (0..32).map(move |bit| bits >> bit & 1 == 1)),
        )
        .filter_map(|(number, is_told)| is_told.then_some(number));
    let (mut across, mut down) = (0.0, 0.0);
    for (number, value) in told.zip(values) {
        let Some(axis) = axes.iter_mut().find(|axis| axis.number == number) else {
            continue;
        };
        let position = number_of(*value);
        let notches = (position - axis.position) / axis.increment;
        axis.position = position;
        match axis.is_horizontal {
            true => across += notches,
            false => down += notches,
        }
    }
    (across, down)
}

/// `value` as a number.
fn number_of(value: Fp3232) -> f64 {
    f64::from(value.integral) + f64::from(value.frac) / FRACTION
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scrolling_is_how_far_an_axis_went_since_last_told() {
        let axis = |number, is_horizontal| Axis {
            increment: 15.0,
            is_horizontal,
            number,
            position: 100.0,
        };
        let mut axes = [axis(2, true), axis(3, false)];
        let at = |integral, frac| Fp3232 { integral, frac };
        // The pointer's own two axes come first, and only what moved is told.
        let values = [at(640, 0), at(130, 0)];
        assert_eq!(moved(&mut axes, &[0b1001], &values), (0.0, 2.0));
        let half = 1 << 31;
        let values = [at(85, 0), at(137, half)];
        assert_eq!(moved(&mut axes, &[0b1100], &values), (-1.0, 0.5));
        assert_eq!(moved(&mut axes, &[0b0011], &values), (0.0, 0.0));
        assert_eq!(number_of(at(-2, half)), -1.5);
    }
}
