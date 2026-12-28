//! The menu bar: the app's own menu, as every app has one, and the menus
//! misty was given for it.

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSMenu, NSMenuDelegate, NSMenuItem,
};
use objc2_foundation::{NSInteger, NSProcessInfo, NSString};

use super::super::{BarKey, BarLine, BarMenu, KeyName, Modifiers};
use super::event_loop::Client;

// ========================================================================
// Constants
// ========================================================================

/// The characters AppKit has for keys that type none (`NSUpArrowFunctionKey`
/// and those after it).
const UP: char = '\u{f700}';
const DOWN: char = '\u{f701}';
const LEFT: char = '\u{f702}';
const RIGHT: char = '\u{f703}';
const F1: u32 = 0xf704;
const INSERT: char = '\u{f727}';
const DELETE: char = '\u{f728}';
const HOME: char = '\u{f729}';
const END: char = '\u{f72b}';
const PAGE_UP: char = '\u{f72c}';
const PAGE_DOWN: char = '\u{f72d}';

// ========================================================================
// Data Structures
// ========================================================================

define_class!(
    // SAFETY: NSObject asks nothing of a class that extends it, and this one
    // has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    /// Hears what the user chooses from the menus given.
    pub(super) struct MenuKeeper;

    // SAFETY: NSObject has all of it.
    unsafe impl NSObjectProtocol for MenuKeeper {}

    // SAFETY: the protocol asks for no method.
    unsafe impl NSMenuDelegate for MenuKeeper {}

    /// What the menus call.
    impl MenuKeeper {
        // SAFETY: an item's action has this type.
        #[unsafe(method(chooseItem:))]
        fn choose_item(&self, item: &NSMenuItem) {
            if let (Some(client), Ok(index)) = (Client::of_thread(), usize::try_from(item.tag())) {
                client.choose(index);
            }
        }

        // The keys shown go to the window like any other, for the app to
        // find what they do.
        // SAFETY: NSMenuDelegate's method has these types, and need not set
        // what the pointers are to when it says no.
        #[unsafe(method(menuHasKeyEquivalent:forEvent:target:action:))]
        fn has_key_equivalent(
            &self,
            _: &NSMenu,
            _: &NSEvent,
            _: *mut *mut AnyObject,
            _: *mut c_void,
        ) -> bool {
            false
        }
    }
);

// ========================================================================
// MenuKeeper Implementations
// ========================================================================

impl MenuKeeper {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's `init` takes nothing and gives the object.
        unsafe { msg_send![super(this), init] }
    }

    /// Puts `menus` in the menu bar, after the app's own.
    pub(super) fn show(&self, menus: &[BarMenu]) {
        let mtm = self.mtm();
        let bar = default_bar(mtm);
        let mut index: NSInteger = 0;
        for menu in menus {
            let shown = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&menu.title));
            shown.setAutoenablesItems(false);
            shown.setDelegate(Some(ProtocolObject::from_ref(self)));
            for line in &menu.lines {
                let Some(line) = line else {
                    shown.addItem(&NSMenuItem::separatorItem(mtm));
                    continue;
                };
                let item = self.item(line);
                item.setTag(index);
                shown.addItem(&item);
                index += 1;
            }
            let place = menu_item(&menu.title, None, "", mtm);
            place.setSubmenu(Some(&shown));
            bar.addItem(&place);
        }
        NSApplication::sharedApplication(mtm).setMainMenu(Some(&bar));
    }

    /// An item for `line` that tells this.
    fn item(&self, line: &BarLine) -> Retained<NSMenuItem> {
        let key = line.key.map(|key| equivalent(key.name).to_string());
        let item = menu_item(
            &line.title,
            Some(sel!(chooseItem:)),
            key.as_deref().unwrap_or_default(),
            self.mtm(),
        );
        if let Some(BarKey { modifiers, .. }) = line.key {
            item.setKeyEquivalentModifierMask(flags(modifiers));
        }
        item.setEnabled(line.is_enabled);
        // SAFETY: this has the action, and the event loop keeps it for as
        // long as it runs.
        unsafe { item.setTarget(Some(self)) };
        item
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The menu bar of an app that gave no menus: the app's menu, as on every
/// app.
pub(super) fn default_bar(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let name = NSProcessInfo::processInfo().processName();
    let command = NSEventModifierFlags::Command;
    let entries = [
        Some((
            format!("Hide {name}"),
            sel!(hide:),
            "h",
            NSEventModifierFlags::empty(),
        )),
        Some((
            "Hide Others".to_owned(),
            sel!(hideOtherApplications:),
            "h",
            NSEventModifierFlags::Option,
        )),
        Some((
            "Show All".to_owned(),
            sel!(unhideAllApplications:),
            "",
            NSEventModifierFlags::empty(),
        )),
        None,
        Some((
            format!("Quit {name}"),
            sel!(terminate:),
            "q",
            NSEventModifierFlags::empty(),
        )),
    ];
    let menu = NSMenu::new(mtm);
    for entry in entries {
        let item = match entry {
            Some((title, action, key, more)) => {
                let item = menu_item(&title, Some(action), key, mtm);
                item.setKeyEquivalentModifierMask(command | more);
                item
            }
            None => NSMenuItem::separatorItem(mtm),
        };
        menu.addItem(&item);
    }
    let bar = NSMenu::new(mtm);
    let app_item = menu_item("", None, "", mtm);
    app_item.setSubmenu(Some(&menu));
    bar.addItem(&app_item);
    bar
}

/// An entry named `title` that asks for `action`, also on `key`.
fn menu_item(
    title: &str,
    action: Option<Sel>,
    key: &str,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    // SAFETY: the actions are ones NSApplication or the keeper has, which
    // take the sender.
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    }
}

/// The character a menu knows the key `name` by.
fn equivalent(name: KeyName) -> char {
    match name {
        KeyName::Backspace => '\u{8}',
        KeyName::Char(c) => c,
        KeyName::Delete => DELETE,
        KeyName::Down => DOWN,
        KeyName::End => END,
        KeyName::Enter => '\r',
        KeyName::Escape => '\u{1b}',
        KeyName::F(number) => {
            char::from_u32(F1 + u32::from(number.saturating_sub(1))).unwrap_or_default()
        }
        KeyName::Home => HOME,
        KeyName::Insert => INSERT,
        KeyName::Left => LEFT,
        KeyName::PageDown => PAGE_DOWN,
        KeyName::PageUp => PAGE_UP,
        KeyName::Right => RIGHT,
        KeyName::Tab => '\t',
        KeyName::Up => UP,
    }
}

/// `modifiers` as AppKit has them.
fn flags(modifiers: Modifiers) -> NSEventModifierFlags {
    let mut flags = NSEventModifierFlags::empty();
    for (is_held, flag) in [
        (modifiers.alt, NSEventModifierFlags::Option),
        (modifiers.ctrl, NSEventModifierFlags::Control),
        (modifiers.logo, NSEventModifierFlags::Command),
        (modifiers.shift, NSEventModifierFlags::Shift),
    ] {
        if is_held {
            flags |= flag;
        }
    }
    flags
}
