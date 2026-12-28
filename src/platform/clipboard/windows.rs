//! What Windows' file manager says beside the files on the clipboard: what
//! a paste is to do with them.

use clipboard_win::{Clipboard, SysResult, raw};

use super::FileOperation;

// ========================================================================
// Constants
// ========================================================================

/// The format it is said in, a number of four bytes.
const DROP_EFFECT: &str = "Preferred DropEffect";

/// The bits of that number.
const COPIES: u32 = 1;
const MOVES: u32 = 2;

/// How often to try while another app has the clipboard open.
const ATTEMPTS: usize = 10;

// ========================================================================
// Functions
// ========================================================================

/// Says beside the files on the clipboard what a paste is to do with them.
pub(super) fn say(operation: FileOperation) -> SysResult<()> {
    let effect = match operation {
        FileOperation::Copy => COPIES,
        FileOperation::Cut => MOVES,
    };
    let Some(format) = raw::register_format(DROP_EFFECT) else {
        return Ok(());
    };
    let _open = Clipboard::new_attempts(ATTEMPTS)?;
    raw::set_without_clear(format.get(), &effect.to_ne_bytes())
}

/// What a paste is to do with the files on the clipboard, or `None` when
/// nothing there says.
pub(super) fn operation() -> Option<FileOperation> {
    let format = raw::register_format(DROP_EFFECT)?;
    let _open = Clipboard::new_attempts(ATTEMPTS).ok()?;
    let mut bytes = Vec::new();
    raw::get_vec(format.get(), &mut bytes).ok()?;
    let effect = u32::from_ne_bytes(bytes.first_chunk().copied()?);
    match effect & MOVES {
        0 => Some(FileOperation::Copy),
        _ => Some(FileOperation::Cut),
    }
}
