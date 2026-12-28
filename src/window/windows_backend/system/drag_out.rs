//! What is dragged from a window to other apps. Windows runs a loop of its
//! own for as long as the drag lasts, and asks objects made here what is
//! dragged and whether to go on.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, E_NOTIMPL,
    GlobalFree, HGLOBAL, OLE_E_ADVISENOTSUPPORTED, S_OK,
};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop,
    IDropSource, IDropSource_Impl,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{DROPFILES, SHCreateStdEnumFmtEtc};
use windows::core::{BOOL, Error, HRESULT, Ref, Result, implement};

use super::super::super::DragData;
use super::drop::png_format;

// ========================================================================
// Data Structures
// ========================================================================

/// Gives what is dragged to the app it is dropped on.
#[implement(IDataObject)]
struct Contents {
    /// It, as Windows lays it out in memory.
    bytes: Vec<u8>,
    /// The one format it is given in.
    format: FORMATETC,
}

/// Says whether a drag goes on, and hears of each step.
#[implement(IDropSource)]
struct Source {
    stepped: Box<dyn Fn()>,
}

// ========================================================================
// Contents Implementations
// ========================================================================

impl Contents {
    /// What gives `data`.
    fn new(data: &DragData) -> Self {
        let (format, bytes) = match data {
            DragData::Files(files) => (CF_HDROP, bytes_of_files(files)),
            DragData::Image(bytes) => (png_format(), bytes.clone()),
            DragData::Text(text) => (CF_UNICODETEXT, bytes_of_text(text)),
        };
        Self {
            bytes,
            format: FORMATETC {
                cfFormat: format.0,
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                ptd: std::ptr::null_mut(),
                tymed: TYMED_HGLOBAL.0 as u32,
            },
        }
    }

    /// Whether it can be given as `wanted` asks for it.
    fn is_given_as(&self, wanted: *const FORMATETC) -> bool {
        // SAFETY: Windows passes a format, for the call only.
        unsafe { wanted.as_ref() }.is_some_and(|wanted| {
            wanted.cfFormat == self.format.cfFormat
                && wanted.dwAspect == self.format.dwAspect
                && wanted.tymed & self.format.tymed != 0
        })
    }
}

impl IDataObject_Impl for Contents_Impl {
    fn GetData(&self, wanted: *const FORMATETC) -> Result<STGMEDIUM> {
        if !self.is_given_as(wanted) {
            return Err(DV_E_FORMATETC.into());
        }
        Ok(STGMEDIUM {
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
            tymed: self.format.tymed,
            u: STGMEDIUM_0 {
                hGlobal: in_shared_memory(&self.bytes)?,
            },
        })
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, wanted: *const FORMATETC) -> HRESULT {
        match self.is_given_as(wanted) {
            true => S_OK,
            false => DV_E_FORMATETC,
        }
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        // SAFETY: the format is copied during the call.
        unsafe { SHCreateStdEnumFmtEtc(&[self.format]) }
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

// ========================================================================
// Source Implementations
// ========================================================================

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escaped: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        (self.stepped)();
        match (escaped.as_bool(), keys.contains(MK_LBUTTON)) {
            (true, _) => DRAGDROP_S_CANCEL,
            (false, true) => S_OK,
            (false, false) => DRAGDROP_S_DROP,
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        (self.stepped)();
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Drags `data` to other apps until the user lets go, calling `stepped`
/// with each step.
pub(crate) fn drag_to_apps(data: &DragData, stepped: impl Fn() + 'static) {
    let contents = IDataObject::from(Contents::new(data));
    let source = IDropSource::from(Source {
        stepped: Box::new(stepped),
    });
    let mut effect = DROPEFFECT_NONE;
    // SAFETY: both objects live through the call, and `effect` is written to
    // during it only.
    let ended = unsafe { DoDragDrop(&contents, &source, DROPEFFECT_COPY, &raw mut effect) };
    if ended.is_err() {
        log::warn!("a drag ended early: {}", Error::from(ended));
    }
}

/// The names of `files` as Windows lists them: a header, then each with a
/// zero after it, and one more zero.
fn bytes_of_files(files: &[PathBuf]) -> Vec<u8> {
    let header = DROPFILES {
        fWide: BOOL::from(true),
        pFiles: size_of::<DROPFILES>() as u32,
        ..DROPFILES::default()
    };
    // SAFETY: the header is as large as said, and made of numbers without a
    // gap between them.
    let header = unsafe {
        std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<DROPFILES>())
    };
    let names = files
        .iter()
        .flat_map(|file| file.as_os_str().encode_wide().chain([0]))
        .chain([0]);
    header
        .iter()
        .copied()
        .chain(names.flat_map(u16::to_ne_bytes))
        .collect()
}

/// `text` as Windows keeps it: both characters at the end of each line, and
/// a zero at the end.
fn bytes_of_text(text: &str) -> Vec<u8> {
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_ne_bytes)
        .collect()
}

/// `bytes` in memory of Windows', for another to let go of.
fn in_shared_memory(bytes: &[u8]) -> Result<HGLOBAL> {
    // SAFETY: the memory is as large as `bytes`, stays in place while it is
    // locked, and is let go of here if it cannot be.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let start: *mut c_void = GlobalLock(memory);
        if start.is_null() {
            let error = Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        start
            .cast::<u8>()
            .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        // It fails to say that nothing holds the memory any more.
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::drop::read;
    use super::*;

    #[test]
    fn test_what_is_dragged_out_reads_the_same_dropped_in() {
        for data in [
            DragData::Files(vec![r"C:\a b.txt".into(), r"C:\ö🙂.txt".into()]),
            DragData::Image(vec![1, 0, 2, 0, 0]),
            DragData::Text("two\nlines, café".to_owned()),
        ] {
            let object = IDataObject::from(Contents::new(&data));
            assert_eq!(read(&object), Some(data));
        }
    }
}
