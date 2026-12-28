//! What is dragged, as AppKit carries it from app to app.

use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, ClassType};
use objc2_app_kit::{
    NSDraggingItem, NSEvent, NSImage, NSPasteboard, NSPasteboardItem, NSPasteboardType,
    NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF,
    NSPasteboardURLReadingFileURLsOnlyKey, NSPasteboardWriting,
};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSNumber, NSPoint, NSRect, NSSize, NSString, NSURL,
};

use super::super::DragData;
use super::view::View;

// ========================================================================
// Functions
// ========================================================================

/// The kinds of things a window takes.
pub(super) fn kinds() -> Retained<NSArray<NSPasteboardType>> {
    // SAFETY: constants of AppKit's, which it never changes.
    let kinds = unsafe {
        [
            NSPasteboardTypeFileURL,
            NSPasteboardTypePNG,
            NSPasteboardTypeTIFF,
            NSPasteboardTypeString,
        ]
    };
    NSArray::from_slice(&kinds)
}

/// What is on `pasteboard`, if misty takes it: files before a picture, as
/// they come with their icons as one, and that before text.
pub(super) fn read(pasteboard: &NSPasteboard) -> Option<DragData> {
    let files = files_on(pasteboard);
    if !files.is_empty() {
        return Some(DragData::Files(files));
    }
    // SAFETY: constants of AppKit's, which it never changes.
    let pictures = unsafe { [NSPasteboardTypePNG, NSPasteboardTypeTIFF] };
    let picture = pictures
        .into_iter()
        .find_map(|kind| pasteboard.dataForType(kind));
    if let Some(picture) = picture.filter(|picture| !picture.is_empty()) {
        return Some(DragData::Image(picture.to_vec()));
    }
    // SAFETY: a constant of AppKit's, which it never changes.
    let kind = unsafe { NSPasteboardTypeString };
    let text = pasteboard.stringForType(kind)?.to_string();
    (!text.is_empty()).then_some(DragData::Text(text))
}

/// The files on `pasteboard`.
fn files_on(pasteboard: &NSPasteboard) -> Vec<PathBuf> {
    let yes = NSNumber::new_bool(true);
    // SAFETY: a constant of AppKit's, which it never changes.
    let only_files = unsafe { NSPasteboardURLReadingFileURLsOnlyKey };
    let options = NSDictionary::from_slices(&[only_files], &[yes.as_ref()]);
    let classes = NSArray::from_slice(&[NSURL::class()]);
    // SAFETY: NSURL can be read from a pasteboard, and the option takes a
    // number that says yes or no.
    let found = unsafe { pasteboard.readObjectsForClasses_options(&classes, Some(&options)) };
    let path_of = |url: &NSURL| {
        // One that names a file by its number is asked for its path.
        let url = url.filePathURL()?;
        Some(PathBuf::from(url.path()?.to_string()))
    };
    let Some(found) = found else {
        return Vec::new();
    };
    found
        .iter()
        .filter_map(|object| object.downcast_ref::<NSURL>().and_then(path_of))
        .collect()
}

/// Has `press`, held on `view` or a popup over it, drag `data`, and says
/// whether there was anything to drag.
pub(super) fn drag(view: &View, press: &NSEvent, data: &DragData) -> bool {
    let at = view.convertPoint_fromView(press.locationInWindow(), None);
    let items: Vec<Retained<NSDraggingItem>> = match data {
        DragData::Files(files) => files
            .iter()
            .map(|file| item_of(ProtocolObject::from_ref(&*url_of(file)), at))
            .collect(),
        DragData::Image(bytes) => {
            let picture = NSPasteboardItem::new();
            // SAFETY: a constant of AppKit's, which it never changes.
            let kind = unsafe { NSPasteboardTypePNG };
            picture.setData_forType(&NSData::with_bytes(bytes), kind);
            vec![item_of(ProtocolObject::from_ref(&*picture), at)]
        }
        DragData::Text(text) => {
            let text = NSString::from_str(text);
            vec![item_of(ProtocolObject::from_ref(&*text), at)]
        }
    };
    if items.is_empty() {
        return false;
    }
    let items = NSArray::from_retained_slice(&items);
    let source = ProtocolObject::from_ref(view);
    let session = view.beginDraggingSessionWithItems_event_source(&items, press, source);
    // The label is misty's own, which does not go back.
    session.setAnimatesToStartingPositionsOnCancelOrFail(false);
    true
}

/// The address of `file`.
fn url_of(file: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()))
}

/// `written`, dragged from `at` without a picture of its own.
fn item_of(
    written: &ProtocolObject<dyn NSPasteboardWriting>,
    at: NSPoint,
) -> Retained<NSDraggingItem> {
    let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), written);
    let size = NSSize::new(1.0, 1.0);
    let blank = NSImage::initWithSize(NSImage::alloc(), size);
    // SAFETY: the contents are an image, as they are to be.
    unsafe { item.setDraggingFrame_contents(NSRect::new(at, size), Some(&blank)) };
    item
}
