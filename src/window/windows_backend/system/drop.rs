//! What other apps drag over a window, which Windows tells through an object
//! registered for it.

use std::cell::Cell;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::Foundation::POINTL;
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Ref, Result, implement, w};

use super::super::super::DragData;
use super::super::event_loop::Client;
use super::Handle;
use super::window::in_window;

// ========================================================================
// Constants
// ========================================================================

/// Asks how many files there are, in place of the number of one.
const COUNT_FILES: u32 = u32::MAX;

// ========================================================================
// Data Structures
// ========================================================================

/// Hears of what is dragged over one window.
#[implement(IDropTarget)]
struct Target {
    /// Whether what is over it is something the window takes.
    takes: Cell<bool>,
    window: Handle,
}

// ========================================================================
// Target Implementations
// ========================================================================

impl Target {
    /// The place in the window that is `at` on the desktop.
    fn place(&self, at: &POINTL) -> (i32, i32) {
        in_window(self.window.raw(), at.x, at.y)
    }

    /// Answers through `effect` what a drop here would do.
    fn answer(&self, effect: *mut DROPEFFECT) {
        let answer = match self.takes.get() {
            true => DROPEFFECT_COPY,
            false => DROPEFFECT_NONE,
        };
        // SAFETY: Windows passes a place to answer to, for the call only.
        if let Some(effect) = unsafe { effect.as_mut() } {
            *effect &= answer;
        }
    }

    /// Runs `follow` with the event loop, unless that has ended.
    fn tell(&self, follow: impl FnOnce(&Client)) {
        if let Some(client) = Client::of_thread() {
            follow(&client);
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.as_ref().and_then(read);
        self.takes.set(data.is_some());
        self.answer(effect);
        let place = self.place(at);
        self.tell(|client| client.follow_drag_in(self.window, place, data));
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.answer(effect);
        if self.takes.get() {
            let place = self.place(at);
            self.tell(|client| client.follow_drag_over(self.window, place));
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if self.takes.take() {
            self.tell(|client| client.follow_drag_out(self.window));
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.as_ref().and_then(read);
        self.takes.set(data.is_some());
        self.answer(effect);
        self.takes.set(false);
        let place = self.place(at);
        self.tell(|client| client.follow_drop(self.window, place, data));
        Ok(())
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Has `window` hear of what is dragged over it.
pub(super) fn watch(window: Handle) -> Result<()> {
    let target = IDropTarget::from(Target {
        takes: Cell::new(false),
        window,
    });
    // SAFETY: the window is this thread's; Windows keeps the object until
    // the window is taken off again, as it is closed.
    unsafe { RegisterDragDrop(window.raw(), &target) }
}

/// The format a picture is given in as a PNG file, which apps agree on by its
/// name.
pub(super) fn png_format() -> CLIPBOARD_FORMAT {
    // SAFETY: the name is a constant, ended by a zero.
    let number = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    // Windows numbers them in the upper half of 16 bits.
    CLIPBOARD_FORMAT(number as u16)
}

/// What misty takes of `object`: its files, or else its picture, or else its
/// text.
pub(super) fn read(object: &IDataObject) -> Option<DragData> {
    let files = read_as(object, CF_HDROP, |memory| files_of(HDROP(memory)));
    files
        .filter(|files| !files.is_empty())
        .map(DragData::Files)
        .or_else(|| {
            let image = read_as(object, png_format(), bytes_of)?;
            (!image.is_empty()).then_some(DragData::Image(image))
        })
        .or_else(|| read_as(object, CF_UNICODETEXT, text_of).map(DragData::Text))
}

/// What `read` makes of the memory `object` gives of itself as `format`, if
/// it can.
fn read_as<T>(
    object: &IDataObject,
    format: CLIPBOARD_FORMAT,
    read: impl FnOnce(*mut std::ffi::c_void) -> T,
) -> Option<T> {
    let wanted = FORMATETC {
        cfFormat: format.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        ptd: std::ptr::null_mut(),
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: what is given is memory, as asked for, and is let go of after
    // it was read.
    unsafe {
        let mut given = object.GetData(&raw const wanted).ok()?;
        let is_memory = given.tymed == wanted.tymed && !given.u.hGlobal.is_invalid();
        let read = is_memory.then(|| read(given.u.hGlobal.0));
        ReleaseStgMedium(&raw mut given);
        read
    }
}

/// The files `dropped` lists.
fn files_of(dropped: HDROP) -> Vec<PathBuf> {
    // SAFETY: without room to write to, it gives the count and the lengths,
    // and otherwise fills the room it is given.
    unsafe {
        (0..DragQueryFileW(dropped, COUNT_FILES, None))
            .map(|file| {
                let length = DragQueryFileW(dropped, file, None) as usize;
                // It ends each with a zero.
                let mut path = vec![0; length + 1];
                DragQueryFileW(dropped, file, Some(&mut path));
                PathBuf::from(OsString::from_wide(&path[..length]))
            })
            .collect()
    }
}

/// All that is in `memory`.
fn bytes_of(memory: *mut std::ffi::c_void) -> Vec<u8> {
    let memory = windows::Win32::Foundation::HGLOBAL(memory);
    // SAFETY: the memory stays in place while it is locked, and is as large
    // as Windows says.
    unsafe {
        let start = GlobalLock(memory).cast::<u8>();
        if start.is_null() {
            return Vec::new();
        }
        let bytes = std::slice::from_raw_parts(start, GlobalSize(memory)).to_vec();
        // It fails to say that nothing holds the memory any more.
        let _ = GlobalUnlock(memory);
        bytes
    }
}

/// The text in `memory`, up to the zero it ends with.
fn text_of(memory: *mut std::ffi::c_void) -> String {
    let memory = windows::Win32::Foundation::HGLOBAL(memory);
    // SAFETY: the memory stays in place while it is locked, and is as large
    // as Windows says.
    unsafe {
        let start = GlobalLock(memory).cast::<u16>();
        if start.is_null() {
            return String::new();
        }
        let units = std::slice::from_raw_parts(start, GlobalSize(memory) / size_of::<u16>());
        let text = units.split(|unit| *unit == 0).next().unwrap_or_default();
        let text = String::from_utf16_lossy(text).replace("\r\n", "\n");
        // It fails to say that nothing holds the memory any more.
        let _ = GlobalUnlock(memory);
        text
    }
}
