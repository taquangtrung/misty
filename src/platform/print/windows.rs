//! The print dialog of Windows, and the pages drawn on the printer it gives:
//! the system reads the document and draws each page as a picture, as fine
//! as the printer needs.

use std::ffi::c_void;
use std::mem;
use std::sync::Arc;
use std::thread;

use image::RgbaImage;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps, HALFTONE, HDC,
    HORZRES, LOGPIXELSX, SRCCOPY, SetStretchBltMode, StretchDIBits, VERTRES,
};
use windows::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Controls::Dialogs::{
    PD_ALLPAGES, PD_NOCURRENTPAGE, PD_NOSELECTION, PD_PAGENUMS, PD_RESULT_PRINT, PD_RETURNDC,
    PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGEXW, PRINTPAGERANGE, PrintDlgExW, START_PAGE_GENERAL,
};
use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
use windows::core::{Error, HSTRING, PCWSTR};

use super::super::super::window::Window;
use super::{PrintAnswer, PrintError, PrintJob, Printed};

// ========================================================================
// Constants
// ========================================================================

/// How many stretches of pages the user may ask for at once.
const MAX_RANGES: usize = 16;

/// The finest a page is drawn, in dots an inch: finer than the eye sees, and
/// a page of it still fits in memory.
const MAX_DOTS_PER_INCH: i32 = 300;

/// How many bits a pixel handed to the printer has.
const BITS_PER_PIXEL: u16 = 32;

// ========================================================================
// Data Structures
// ========================================================================

/// The printer the user chose, let go of when dropped.
struct Printer {
    /// What is drawn on to print.
    hdc: HDC,
    /// The pages asked for, counted from 1, both ends included; `None` for
    /// all.
    ranges: Option<Vec<PRINTPAGERANGE>>,
}

/// A thread's use of the system's objects, given up when dropped.
struct ObjectsInUse;

// ========================================================================
// ObjectsInUse Implementations
// ========================================================================

impl ObjectsInUse {
    /// Readies this thread for a dialog.
    #[allow(unsafe_code)]
    fn begin() -> Result<Self, Error> {
        // SAFETY: the thread is new and used nothing yet; what this begins
        // is ended on the same thread, as the value never leaves it.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self)
    }
}

impl Drop for ObjectsInUse {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: it ends what `begin` began on this thread.
        unsafe { CoUninitialize() };
    }
}

// ========================================================================
// Printer Implementations
// ========================================================================

impl Printer {
    /// Has the user choose a printer in the dialog over `owner`, for a
    /// document of `pages` pages; `None` when they close it.
    #[allow(unsafe_code)]
    fn choose(owner: HWND, pages: u32) -> Result<Option<Self>, Error> {
        let mut ranges = [PRINTPAGERANGE::default(); MAX_RANGES];
        ranges[0] = PRINTPAGERANGE {
            nFromPage: 1,
            nToPage: pages,
        };
        let mut dialog = PRINTDLGEXW {
            Flags: PD_ALLPAGES
                | PD_NOCURRENTPAGE
                | PD_NOSELECTION
                | PD_RETURNDC
                | PD_USEDEVMODECOPIESANDCOLLATE,
            hwndOwner: owner,
            lStructSize: mem::size_of::<PRINTDLGEXW>() as u32,
            lpPageRanges: ranges.as_mut_ptr(),
            nCopies: 1,
            nMaxPage: pages,
            nMaxPageRanges: MAX_RANGES as u32,
            nMinPage: 1,
            nPageRanges: 1,
            nStartPage: START_PAGE_GENERAL,
            ..PRINTDLGEXW::default()
        };
        // SAFETY: the structure says its size, and the ranges it points to
        // outlive the call and are as many as it says.
        unsafe { PrintDlgExW(&raw mut dialog) }?;
        let has_ranges = dialog.Flags.contains(PD_PAGENUMS);
        let count = (dialog.nPageRanges as usize).min(MAX_RANGES);
        let printer = (!dialog.hDC.is_invalid()).then(|| Self {
            hdc: dialog.hDC,
            ranges: has_ranges.then(|| ranges[..count].to_vec()),
        });
        Ok(printer.filter(|_| dialog.dwResultAction == PD_RESULT_PRINT))
    }

    /// Whether the user asked for the page `number`, counted from 1.
    fn wants(&self, number: u32) -> bool {
        self.ranges.as_ref().is_none_or(|ranges| {
            ranges
                .iter()
                .any(|range| (range.nFromPage..=range.nToPage).contains(&number))
        })
    }

    /// How many dots across and down the printer prints on a sheet, and how
    /// many an inch.
    #[allow(unsafe_code)]
    fn dots(&self) -> (i32, i32, i32) {
        // SAFETY: the printer is open until this is dropped.
        unsafe {
            (
                GetDeviceCaps(Some(self.hdc), HORZRES),
                GetDeviceCaps(Some(self.hdc), VERTRES),
                GetDeviceCaps(Some(self.hdc), LOGPIXELSX),
            )
        }
    }

    /// Prints the pages of `document` asked for, as one job named `title`.
    #[allow(unsafe_code)]
    fn print(&self, document: &PdfDocument, title: &str) -> Result<(), Error> {
        let title = HSTRING::from(title);
        let about = DOCINFOW {
            cbSize: mem::size_of::<DOCINFOW>() as i32,
            lpszDocName: PCWSTR(title.as_ptr()),
            ..DOCINFOW::default()
        };
        // SAFETY: the title outlives the call, and the printer is open.
        if unsafe { StartDocW(self.hdc, &raw const about) } <= 0 {
            return Err(Error::from_thread());
        }
        let printed = (0..document.PageCount()?)
            .filter(|index| self.wants(index + 1))
            .try_for_each(|index| self.print_page(document, index));
        // SAFETY: the job begun above is ended once, either way.
        unsafe {
            match printed {
                Ok(()) => EndDoc(self.hdc),
                Err(_) => AbortDoc(self.hdc),
            }
        };
        printed
    }

    /// Prints the page `index` of `document` on a sheet of its own, as large
    /// as fits, in the middle.
    #[allow(unsafe_code)]
    fn print_page(&self, document: &PdfDocument, index: u32) -> Result<(), Error> {
        let (across, down, per_inch) = self.dots();
        let page = document.GetPage(index)?;
        let size = page.Size()?;
        let scale = (across as f32 / size.Width).min(down as f32 / size.Height);
        let (width, height) = ((size.Width * scale) as i32, (size.Height * scale) as i32);
        let finer = (per_inch / MAX_DOTS_PER_INCH).max(1);
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth((width / finer).max(1) as u32)?;
        options.SetDestinationHeight((height / finer).max(1) as u32)?;
        let drawn = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&drawn, &options)?
            .join()?;
        let picture = image::load_from_memory(&read_all(&drawn)?)
            .map_err(|error| Error::new(windows::Win32::Foundation::E_FAIL, error.to_string()))?
            .into_rgba8();
        let place = ((across - width) / 2, (down - height) / 2, width, height);
        // SAFETY: a job is under way on the open printer.
        if unsafe { StartPage(self.hdc) } <= 0 {
            return Err(Error::from_thread());
        }
        self.draw(picture, place);
        // SAFETY: it ends the page begun above.
        match unsafe { EndPage(self.hdc) } > 0 {
            true => Ok(()),
            false => Err(Error::from_thread()),
        }
    }

    /// Draws `picture` on the page at the left, top, width, and height of
    /// `place`.
    #[allow(unsafe_code)]
    fn draw(&self, picture: RgbaImage, (x, y, width, height): (i32, i32, i32, i32)) {
        let (from_width, from_height) = (picture.width() as i32, picture.height() as i32);
        let mut pixels = picture.into_raw();
        // The system keeps blue first.
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biBitCount: BITS_PER_PIXEL,
                biCompression: BI_RGB.0,
                // Below zero for rows from the top.
                biHeight: -from_height,
                biPlanes: 1,
                biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: from_width,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        // SAFETY: the pixels are as many as the header says, four bytes
        // each, and outlive the call; the printer is open.
        unsafe {
            SetStretchBltMode(self.hdc, HALFTONE);
            StretchDIBits(
                self.hdc,
                x,
                y,
                width,
                height,
                0,
                0,
                from_width,
                from_height,
                Some(pixels.as_ptr().cast::<c_void>()),
                &raw const info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }
}

impl Drop for Printer {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the dialog gave it to be deleted by whoever asked, once.
        let _ = unsafe { DeleteDC(self.hdc) };
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Shows the dialog for `job` over `parent`, if any, and calls `answer`
/// once it is printed or the dialog closed.
pub(crate) fn show(job: PrintJob, parent: Option<&Arc<Window>>, answer: PrintAnswer) {
    let owner = parent.and_then(|window| match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(window) => Some(window.hwnd.get()),
        _ => None,
    });
    thread::spawn(move || {
        answer(print(&job, owner).map_err(|error| PrintError::Failed(error.message())));
    });
}

/// Shows the dialog for `job` over the window `owner`, prints, and waits.
#[allow(unsafe_code)]
fn print(job: &PrintJob, owner: Option<isize>) -> Result<Printed, Error> {
    let _objects = ObjectsInUse::begin()?;
    let document = read_document(&job.bytes)?;
    let owner = match owner {
        Some(owner) => HWND(owner as *mut c_void),
        // SAFETY: it only asks for a number. The dialog refuses to open
        // over nothing.
        None => unsafe { GetDesktopWindow() },
    };
    let Some(printer) = Printer::choose(owner, document.PageCount()?)? else {
        return Ok(Printed::Cancelled);
    };
    printer.print(&document, &job.title)?;
    Ok(Printed::Sent)
}

/// The document of `bytes`.
fn read_document(bytes: &[u8]) -> Result<PdfDocument, Error> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    // Left attached, it would close the stream.
    writer.DetachStream()?;
    stream.Seek(0)?;
    PdfDocument::LoadFromStreamAsync(&stream)?.join()
}

/// Everything in `stream`.
fn read_all(stream: &InMemoryRandomAccessStream) -> Result<Vec<u8>, Error> {
    let size = u32::try_from(stream.Size()?).unwrap_or(u32::MAX);
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}
