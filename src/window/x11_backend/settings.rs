//! The desktop's settings on X11, of which the scale is used: the settings
//! manager's (XSETTINGS), else the resource database's. An environment
//! variable goes before both.

use std::env;

use x11rb::protocol::xproto::{Atom, ChangeWindowAttributesAux, ConnectionExt, EventMask};
use x11rb::resource_manager;

use super::super::SystemError;
use super::server::{Server, is_scale, scale_at_dpi};

// ========================================================================
// Constants
// ========================================================================

/// The setting that holds the dots per inch, in 1024ths.
const DPI_SETTING: &[u8] = b"Xft/DPI";
const DPI_UNIT: f64 = 1024.0;

/// The resource that holds the dots per inch.
const DPI_RESOURCE: &str = "Xft.dpi";

/// The environment variables that hold the scale, or say that each display
/// has its own; the second is winit's, which misty opened its windows with
/// before.
const SCALE_VARIABLES: [&str; 2] = ["MISTY_X11_SCALE_FACTOR", "WINIT_X11_SCALE_FACTOR"];
const BY_DISPLAY: &str = "randr";

/// The kinds of a setting's value.
const NUMBER: u8 = 0;
const TEXT: u8 = 1;
const COLOR: u8 = 2;

/// The first byte of settings whose numbers start with their largest part.
const LARGEST_FIRST: u8 = 1;

/// The bytes before the first setting, their count the last four.
const HEADER: usize = 12;

/// The bytes of a color and of the number that counts a setting's changes.
const COLOR_LENGTH: usize = 8;
const SERIAL_LENGTH: usize = 4;

// ========================================================================
// Data Structures
// ========================================================================

/// The desktop's settings, followed as they change.
pub(super) struct Settings {
    /// The scale the environment asks for, before the desktop's.
    forced: Option<ForcedScale>,
    /// The window whose property holds them, while a manager runs.
    pub(super) holder: Option<u32>,
    /// The scale the user chose for every display, if they did.
    pub(super) scale: Option<f64>,
    /// The selection the settings manager owns.
    pub(super) selection: Atom,
}

/// The scale an environment variable asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ForcedScale {
    /// The one of each display, whatever the desktop's settings say.
    ByDisplay,
    /// This one, on every display.
    Fixed(f64),
}

/// Reads settings from first to last.
struct Reader<'a> {
    bytes: &'a [u8],
    largest_first: bool,
}

// ========================================================================
// Settings Implementations
// ========================================================================

impl Settings {
    /// The settings on `server` now.
    pub(super) fn new(server: &Server) -> Result<Self, SystemError> {
        let name = format!("_XSETTINGS_S{}", server.screen);
        let selection = server.connection.intern_atom(false, name.as_bytes())?;
        let mut settings = Self {
            forced: forced_scale(),
            holder: None,
            scale: None,
            selection: selection.reply()?.atom,
        };
        settings.find_holder(server)?;
        Ok(settings)
    }

    /// Follows the settings manager running now, if any does.
    pub(super) fn find_holder(&mut self, server: &Server) -> Result<(), SystemError> {
        let connection = &server.connection;
        let owner = connection
            .get_selection_owner(self.selection)?
            .reply()?
            .owner;
        self.holder = (owner != x11rb::NONE).then_some(owner);
        if let Some(holder) = self.holder {
            let changes = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
            let watched = ChangeWindowAttributesAux::new().event_mask(changes);
            connection.change_window_attributes(holder, &watched)?;
        }
        self.read(server)
    }

    /// Reads the settings anew.
    pub(super) fn read(&mut self, server: &Server) -> Result<(), SystemError> {
        let managed = self
            .holder
            .and_then(|holder| {
                server
                    .property(holder, server.atoms._XSETTINGS_SETTINGS)
                    .ok()
            })
            .and_then(|property| dpi_of(&property.value));
        let dpi = match managed {
            Some(dpi) => Some(dpi),
            None => resource_manager::new_from_default(&server.connection)?
                .get_value(DPI_RESOURCE, "")
                .ok()
                .flatten(),
        };
        self.scale = match self.forced {
            Some(ForcedScale::ByDisplay) => None,
            Some(ForcedScale::Fixed(scale)) => Some(scale),
            None => dpi.and_then(scale_at_dpi),
        };
        Ok(())
    }
}

// ========================================================================
// Reader Implementations
// ========================================================================

impl<'a> Reader<'a> {
    /// The next `length` bytes, or `None` past the end.
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(length)?;
        self.bytes = rest;
        Some(taken)
    }

    /// The next `length` bytes, with those that fill them up to four.
    fn take_padded(&mut self, length: usize) -> Option<&'a [u8]> {
        self.take(length.checked_next_multiple_of(4)?)?
            .get(..length)
    }

    fn short(&mut self) -> Option<u16> {
        let bytes = self.take(2)?.try_into().ok()?;
        Some(match self.largest_first {
            true => u16::from_be_bytes(bytes),
            false => u16::from_le_bytes(bytes),
        })
    }

    fn long(&mut self) -> Option<u32> {
        let bytes = self.take(4)?.try_into().ok()?;
        Some(match self.largest_first {
            true => u32::from_be_bytes(bytes),
            false => u32::from_le_bytes(bytes),
        })
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The dots per inch in the settings `bytes`, as the XSETTINGS protocol lays
/// them out; `None` when they are not there or not whole.
fn dpi_of(bytes: &[u8]) -> Option<f64> {
    let mut reader = Reader {
        bytes: bytes.get(HEADER - 4..)?,
        largest_first: *bytes.first()? == LARGEST_FIRST,
    };
    for _ in 0..reader.long()? {
        let kind = reader.take(2)?[0];
        let length = reader.short()?;
        let name = reader.take_padded(length.into())?;
        reader.take(SERIAL_LENGTH)?;
        match kind {
            NUMBER => {
                let value = reader.long()?.cast_signed();
                if name == DPI_SETTING {
                    // Below zero, the desktop leaves it to the app.
                    return (value > 0).then(|| f64::from(value) / DPI_UNIT);
                }
            }
            TEXT => {
                let length = reader.long()?;
                reader.take_padded(usize::try_from(length).ok()?)?;
            }
            COLOR => {
                reader.take(COLOR_LENGTH)?;
            }
            _ => return None,
        }
    }
    None
}

/// The scale the environment asks for, if it does.
fn forced_scale() -> Option<ForcedScale> {
    let (name, value) = SCALE_VARIABLES
        .iter()
        .find_map(|name| Some((name, env::var(name).ok()?)))?;
    let forced = parse_scale(&value);
    if forced.is_none() {
        log::warn!("{name} is ignored: set it to a number such as 1.5, or to {BY_DISPLAY}");
    }
    forced
}

/// The scale `value` asks for, or `None` when that is none.
fn parse_scale(value: &str) -> Option<ForcedScale> {
    let value = value.trim();
    if value.eq_ignore_ascii_case(BY_DISPLAY) {
        return Some(ForcedScale::ByDisplay);
    }
    let scale = value.parse().ok()?;
    is_scale(scale).then_some(ForcedScale::Fixed(scale))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// A setting named `name` of `kind`, with `value` as laid out.
    fn setting(kind: u8, name: &str, value: &[u8]) -> Vec<u8> {
        let mut bytes = vec![kind, 0];
        bytes.extend((name.len() as u16).to_le_bytes());
        bytes.extend(name.as_bytes());
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes.extend([0; SERIAL_LENGTH]);
        bytes.extend(value);
        bytes
    }

    fn settings(each: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = vec![0; HEADER - 4];
        bytes.extend((each.len() as u32).to_le_bytes());
        bytes.extend(each.concat());
        bytes
    }

    #[test]
    fn test_the_scale_is_found_among_settings_of_every_kind() {
        let theme = setting(TEXT, "Net/ThemeName", b"\x05\0\0\0Greys\0\0\0");
        let color = setting(COLOR, "Net/Color", &[7; COLOR_LENGTH]);
        let dpi = setting(NUMBER, "Xft/DPI", &(144 * 1024_i32).to_le_bytes());
        let unset = setting(NUMBER, "Xft/DPI", &(-1_i32).to_le_bytes());
        let whole = settings(&[theme.clone(), color, dpi]);
        assert_eq!(dpi_of(&whole), Some(144.0));
        assert_eq!(dpi_of(&settings(&[theme, unset])), None);
        for length in 0..whole.len() {
            assert_eq!(dpi_of(&whole[..length]), None, "cut short at {length}");
        }
    }

    #[test]
    fn test_the_environment_asks_for_a_number_or_each_displays_own_scale() {
        assert_eq!(parse_scale("1.5"), Some(ForcedScale::Fixed(1.5)));
        assert_eq!(parse_scale(" randr "), Some(ForcedScale::ByDisplay));
        for nonsense in ["", "big", "0", "-1", "NaN", "inf", "400"] {
            assert_eq!(parse_scale(nonsense), None, "{nonsense}");
        }
    }
}
