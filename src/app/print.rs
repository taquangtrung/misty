//! [`PrintDialog`]: the system's own dialog to print a document, behind the
//! `print` feature. It runs beside the event loop, so the app keeps drawing,
//! and how it ended comes back to
//! [`Application::message`](crate::Application::message).

use std::sync::Arc;

use super::super::platform::print::{self, PrintError, PrintJob, Printed};
use super::super::platform::waker::Waker;
use super::super::platform::window_id::WindowId;
use super::super::window::Window;
use super::application::AppContext;

// ========================================================================
// Data Structures
// ========================================================================

/// The system's print dialog for a PDF document, one made with
/// [`Pdf`](crate::Pdf) or any other: the user chooses the printer, the pages,
/// and how many copies, and the system prints.
///
/// ```no_run
/// use misty::{AppContext, Paper, Pdf, PrintDialog, PrintError, Printed, WindowId};
///
/// enum Message {
///     Printed(Result<Printed, PrintError>),
/// }
///
/// fn print(
///     cx: &AppContext<'_, Message>,
///     window: WindowId,
/// ) -> Result<(), misty::PdfError> {
///     let mut pdf = Pdf::new(Paper::A4);
///     pdf.page(|_frame, _area| { /* Draw the page. */ });
///     PrintDialog::new("A letter", pdf.finish()?).show(cx, window, Message::Printed);
///     Ok(())
/// }
/// ```
pub struct PrintDialog {
    /// What is printed.
    job: PrintJob,
}

// ========================================================================
// PrintDialog Implementations
// ========================================================================

impl PrintDialog {
    /// A dialog to print `pdf`, the bytes of a PDF document, which the
    /// printer's queue calls `title`.
    pub fn new(title: impl Into<String>, pdf: Vec<u8>) -> Self {
        Self {
            job: PrintJob {
                bytes: pdf,
                title: title.into(),
            },
        }
    }

    /// Shows the dialog over `window` without blocking the event loop. Once
    /// the document is on its way to the printer, or the user closed the
    /// dialog, `message` makes a message of how it ended, which reaches
    /// [`Application::message`](crate::Application::message).
    pub fn show<M: Send + 'static>(
        self,
        cx: &AppContext<'_, M>,
        window: WindowId,
        message: impl FnOnce(Result<Printed, PrintError>) -> M + Send + 'static,
    ) {
        self.start(cx.window_handle(window).as_ref(), cx.waker(), message);
    }

    /// Shows the dialog as [`PrintDialog::show`] does but over no window in
    /// particular, its end sent through `waker`: for an app of
    /// `misty::view`, which holds the waker its
    /// [`App::start`](crate::App::start) was given.
    pub fn show_through<M: Send + 'static>(
        self,
        waker: &Waker<M>,
        message: impl FnOnce(Result<Printed, PrintError>) -> M + Send + 'static,
    ) {
        self.start(None, waker.clone(), message);
    }

    /// Shows the dialog over `parent`, if any, `waker` sending what
    /// `message` makes of its end.
    fn start<M: Send + 'static>(
        self,
        parent: Option<&Arc<Window>>,
        waker: Waker<M>,
        message: impl FnOnce(Result<Printed, PrintError>) -> M + Send + 'static,
    ) {
        let answer = Box::new(move |ended| {
            // An app that quit meanwhile has no use for it.
            let _ = waker.send(message(ended));
        });
        print::show(self.job, parent, answer);
    }
}
