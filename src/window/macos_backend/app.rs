//! The app as AppKit sees it: its start and end, and the run loop that
//! hands out events.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSEvent, NSEventMask, NSEventModifierFlags, NSEventSubtype,
    NSEventType,
};
use objc2_core_foundation::{
    CFAbsoluteTimeGetCurrent, CFIndex, CFRetained, CFRunLoop, CFRunLoopActivity, CFRunLoopObserver,
    CFRunLoopTimer, kCFRunLoopCommonModes,
};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSBundle, NSDictionary, NSNotification, NSNumber,
    NSPoint, NSUserDefaults, ns_string,
};

use super::event_loop::Client;
use super::{keyboard, menu};

// ========================================================================
// Constants
// ========================================================================

/// What says why the system quits an app: with it, that it ends itself.
const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");

/// So many seconds that a timer never gets there.
const NEVER: f64 = 1.0e10;

// ========================================================================
// Data Structures
// ========================================================================

define_class!(
    // SAFETY: NSObject asks nothing of a class that extends it, and this one
    // has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    /// Hears of the app's start and end.
    pub(super) struct AppDelegate;

    // SAFETY: NSObject has all of it.
    unsafe impl NSObjectProtocol for AppDelegate {}

    // SAFETY: the methods have the types the protocol gives them.
    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _: &NSNotification) {
            finish_launch(self.mtm());
            if let Some(client) = Client::of_thread() {
                client.start();
            }
        }

        // SAFETY: as above.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _: &NSApplication) -> NSApplicationTerminateReply {
            let Some(client) = Client::of_thread() else {
                return NSApplicationTerminateReply::TerminateNow;
            };
            // The user logging out is not asked anything, but the app may
            // save.
            let asked = match is_system_quitting() {
                true => {
                    client.end_session();
                    false
                }
                false => client.ask_all_to_close(),
            };
            match asked {
                true => NSApplicationTerminateReply::TerminateCancel,
                false => NSApplicationTerminateReply::TerminateNow,
            }
        }

        // SAFETY: as above.
        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn supports_secure_restorable_state(&self, _: &NSApplication) -> bool {
            true
        }
    }
);

/// Has the event loop take a turn each time the run loop is about to sleep,
/// also in one of the system's own; until dropped.
pub(super) struct Observer(CFRetained<CFRunLoopObserver>);

/// Wakes the run loop at a time.
pub(super) struct Alarm(CFRetained<CFRunLoopTimer>);

/// Hands on the keys that AppKit would keep: those released while Cmd is
/// held, and those the menu bar shows; until dropped.
pub(super) struct KeyWatch(Option<Retained<AnyObject>>);

// ========================================================================
// AppDelegate Implementations
// ========================================================================

impl AppDelegate {
    /// Makes one and has the app tell it.
    pub(super) fn install(app: &NSApplication) -> Retained<Self> {
        let this = Self::alloc(app.mtm()).set_ivars(());
        // SAFETY: NSObject's `init` takes nothing and gives the object.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        app.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        this
    }
}

// ========================================================================
// Observer Implementations
// ========================================================================

impl Observer {
    /// Starts observing the main run loop.
    pub(super) fn new() -> Option<Self> {
        let before_sleep = CFRunLoopActivity::BeforeWaiting | CFRunLoopActivity::Exit;
        // SAFETY: the callback takes no context, and is there for the whole
        // life of the program.
        let observer = unsafe {
            CFRunLoopObserver::new(
                None,
                before_sleep.0,
                true,
                CFIndex::MAX,
                Some(take_turn),
                ptr::null_mut(),
            )
        }?;
        // SAFETY: a constant of the system's, which it never changes.
        let modes = unsafe { kCFRunLoopCommonModes };
        CFRunLoop::main()?.add_observer(Some(&observer), modes);
        Some(Self(observer))
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.0.invalidate();
    }
}

// ========================================================================
// Alarm Implementations
// ========================================================================

impl Alarm {
    /// An alarm of the main run loop that is not set.
    pub(super) fn new() -> Option<Self> {
        // SAFETY: the callback takes no context, and is there for the whole
        // life of the program.
        let timer = unsafe {
            CFRunLoopTimer::new(
                None,
                CFAbsoluteTimeGetCurrent() + NEVER,
                NEVER,
                0,
                0,
                Some(only_wake),
                ptr::null_mut(),
            )
        }?;
        // SAFETY: a constant of the system's, which it never changes.
        let modes = unsafe { kCFRunLoopCommonModes };
        CFRunLoop::main()?.add_timer(Some(&timer), modes);
        Some(Self(timer))
    }

    /// Has it go off at `deadline`, or not at all without.
    pub(super) fn set(&self, deadline: Option<Instant>) {
        let left = deadline.map_or(NEVER, |deadline| {
            let left = deadline.saturating_duration_since(Instant::now());
            left.as_secs_f64().min(NEVER)
        });
        self.0.set_next_fire_date(CFAbsoluteTimeGetCurrent() + left);
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        self.0.invalidate();
    }
}

// ========================================================================
// KeyWatch Implementations
// ========================================================================

impl KeyWatch {
    /// Starts watching the keys of the app.
    pub(super) fn new() -> Self {
        let hand_on = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit gives an event that is there during the call.
            let key = unsafe { event.as_ref() };
            let is_kept = match keyboard::is_press(key) {
                true => Client::of_thread().is_some_and(|client| client.is_menu_key(key)),
                false => {
                    let held = key.modifierFlags();
                    held.contains(NSEventModifierFlags::Command)
                }
            };
            let window = MainThreadMarker::new()
                .filter(|_| is_kept)
                .and_then(|mtm| NSApplication::sharedApplication(mtm).keyWindow());
            match window {
                Some(window) => {
                    window.sendEvent(key);
                    ptr::null_mut()
                }
                None => event.as_ptr(),
            }
        });
        let mask = NSEventMask::KeyDown | NSEventMask::KeyUp;
        // SAFETY: the block gives back the event it got, or none.
        let watch =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &hand_on) };
        Self(watch)
    }
}

impl Drop for KeyWatch {
    fn drop(&mut self) {
        if let Some(watch) = &self.0 {
            // SAFETY: it is one AppKit gave, and is taken away once.
            unsafe { NSEvent::removeMonitor(watch) };
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The proof that this is the main thread, where all of AppKit lives.
pub(super) fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("windows are used on the main thread only")
}

/// Wakes the main run loop, from any thread.
pub(super) fn wake() {
    if let Some(run_loop) = CFRunLoop::main() {
        run_loop.wake_up();
    }
}

/// Has `app` return from running.
pub(super) fn stop(app: &NSApplication) {
    app.stop(None);
    // It looks whether it is to stop only after an event.
    let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::ApplicationDefined,
        NSPoint::ZERO,
        NSEventModifierFlags::empty(),
        0.0,
        0,
        None,
        NSEventSubtype::WindowExposed.0,
        0,
        0,
    );
    if let Some(event) = event {
        app.postEvent_atStart(&event, true);
    }
}

/// Gives the app what every other on the desktop has, now that it runs.
fn finish_launch(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    // A bundle says itself whether the Dock shows it.
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    }
    keep_keys_repeating();
    if app.mainMenu().is_none() {
        app.setMainMenu(Some(&menu::default_bar(mtm)));
    }
    // What replaces it only asks, and a program started from a terminal is
    // not given the keyboard then.
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
}

/// Has a key held repeat, where the system would offer accents for it, unless
/// the user chose that.
fn keep_keys_repeating() {
    let no = NSNumber::new_bool(false);
    let no: &AnyObject = no.as_ref();
    let defaults = NSDictionary::from_slices(&[ns_string!("ApplePressAndHoldEnabled")], &[no]);
    // SAFETY: a number that says yes or no is what the setting is.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
}

/// Whether the app is told to quit because the user logs out or the
/// computer turns off.
fn is_system_quitting() -> bool {
    let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else {
        return false;
    };
    // SAFETY: the method takes such a number and gives a descriptor, or none.
    let reason: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![&*event, attributeDescriptorForKeyword: QUIT_REASON] };
    reason.is_some()
}

/// Has the event loop of the thread take a turn.
extern "C-unwind" fn take_turn(_: *mut CFRunLoopObserver, _: CFRunLoopActivity, _: *mut c_void) {
    if let Some(client) = Client::of_thread() {
        client.turn_inside();
    }
}

/// Does nothing: that it is called wakes the run loop.
extern "C-unwind" fn only_wake(_: *mut CFRunLoopTimer, _: *mut c_void) {}
