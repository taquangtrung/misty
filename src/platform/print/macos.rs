//! The print dialog of macOS, for a document read by its PDFKit.

use std::sync::Arc;

use dispatch2::DispatchQueue;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::NSPrintInfo;
use objc2_foundation::{NSData, NSString};
use objc2_pdf_kit::{PDFDocument, PDFPrintScalingMode};

use super::super::super::window::Window;
use super::{PrintAnswer, PrintError, PrintJob, Printed};

// ========================================================================
// Functions
// ========================================================================

/// Shows the dialog for `job` and calls `answer` once it is closed. It is
/// the app's own window, so it needs no parent. It is shown once the event
/// being handled is done with, as it handles those that follow until it is
/// closed.
pub(crate) fn show(job: PrintJob, _parent: Option<&Arc<Window>>, answer: PrintAnswer) {
    DispatchQueue::main().exec_async(move || answer(print(&job)));
}

/// Shows the dialog for `job` and waits for the user.
#[allow(unsafe_code)]
fn print(job: &PrintJob) -> Result<Printed, PrintError> {
    let failed = |why: &str| PrintError::Failed(why.to_owned());
    let Some(main) = MainThreadMarker::new() else {
        return Err(failed("not asked on the main thread"));
    };
    let data = NSData::with_bytes(&job.bytes);
    // SAFETY: the document copies nothing it is not given, and both calls
    // take and give objects this function owns, on the main thread.
    let operation = unsafe {
        PDFDocument::initWithData(PDFDocument::alloc(), &data)
            .ok_or_else(|| failed("macOS cannot read the document"))?
            .printOperationForPrintInfo_scalingMode_autoRotate(
                Some(&NSPrintInfo::sharedPrintInfo()),
                PDFPrintScalingMode::PageScaleDownToFit,
                true,
                main,
            )
            .ok_or_else(|| failed("macOS cannot print the document"))?
    };
    operation.setJobTitle(Some(&NSString::from_str(&job.title)));
    // It says no more than whether it printed; the system tells the user of
    // anything that went wrong itself.
    match operation.runOperation() {
        true => Ok(Printed::Sent),
        false => Ok(Printed::Cancelled),
    }
}
