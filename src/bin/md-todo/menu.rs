//! The View menu in the Mac menu bar.
//!
//! cpui draws its menus inside the window. The menu bar belongs to the system, so this builds
//! a View menu with AppKit and adds it next to the application menu that the window library
//! makes. A pick is queued here, and the window is woken to act on it.

use std::sync::Mutex;

use cpui::Waker;

use crate::app::{Layout, TextStep, can_step};

/// What was picked in the menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Layout(Layout),
    Text(TextStep),
}

/// The menu, from the top: a title, the key that goes with Command, and what it picks. `None`
/// is a line between two groups.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const ITEMS: [Option<(&str, &str, Pick)>; 6] = [
    Some(("Default", "", Pick::Layout(Layout::Default))),
    Some(("By Priority", "", Pick::Layout(Layout::ByPriority))),
    None,
    Some(("Bigger Text", "+", Pick::Text(TextStep::Bigger))),
    Some(("Smaller Text", "-", Pick::Text(TextStep::Smaller))),
    Some(("Default Text Size", "0", Pick::Text(TextStep::Default))),
];

/// The picks the window has not acted on yet.
static PICKS: Mutex<Vec<Pick>> = Mutex::new(Vec::new());

fn picks() -> std::sync::MutexGuard<'static, Vec<Pick>> {
    PICKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Queues a pick, as the menu does when an item is chosen.
pub fn queue(pick: Pick) {
    picks().push(pick);
}

/// Takes the picks made since the last call.
pub fn take_picks() -> Vec<Pick> {
    std::mem::take(&mut *picks())
}

/// Puts the View menu in the menu bar. Returns whether it is there now: only on a Mac, and
/// only once the app has its menu bar. `waker` wakes the window after a pick.
pub fn install(waker: Waker) -> bool {
    #[cfg(target_os = "macos")]
    return mac::install(waker);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = waker;
        false
    }
}

/// Checks the layout in use, and greys out the text sizes that cannot be picked.
pub fn show(layout: Layout, text_size: f32) {
    #[cfg(target_os = "macos")]
    mac::show(|pick| match pick {
        Pick::Layout(choice) => (choice == layout, true),
        Pick::Text(step) => (false, can_step(step, text_size)),
    });
    #[cfg(not(target_os = "macos"))]
    let _ = (layout, text_size, can_step);
}

/// Chooses the item called `title`, as a click on it does, and returns what the menu bar holds
/// and whether there is such an item. For checking by hand that a pick reaches a real window.
pub fn choose(title: &str) -> String {
    #[cfg(target_os = "macos")]
    return format!("menu bar {:?}, {title:?} chosen: {}", mac::bar(), mac::choose(title));
    #[cfg(not(target_os = "macos"))]
    format!("no menu bar, {title:?} not chosen")
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::sync::OnceLock;

    use cpui::Waker;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability, sel};
    use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem, NSWindow};
    use objc2_foundation::{MainThreadMarker, NSString};

    use super::{ITEMS, Pick, queue};

    /// Wakes the window. Set once, when the menu is made.
    static WAKER: OnceLock<Waker> = OnceLock::new();

    /// What the menu bar holds for the View menu.
    struct ViewMenu {
        menu: Retained<NSMenu>,
        items: Vec<(Pick, Retained<NSMenuItem>)>,
        /// The items call this object. A menu item does not keep its target alive.
        _target: Retained<Target>,
    }

    thread_local! {
        /// Made on the main thread, and only ever used there.
        static MENU: RefCell<Option<ViewMenu>> = const { RefCell::new(None) };
    }

    declare_class!(
        struct Target;

        // SAFETY: the superclass is NSObject, which has no rules for subclasses, and the
        // object is only made and used on the main thread.
        unsafe impl ClassType for Target {
            type Super = NSObject;
            type Mutability = mutability::MainThreadOnly;
            const NAME: &'static str = "MdTodoViewMenuTarget";
        }

        impl DeclaredClass for Target {}

        unsafe impl Target {
            /// Called by AppKit when an item is chosen. The item's tag is its place in `ITEMS`.
            #[method(picked:)]
            fn picked(&self, sender: &NSMenuItem) {
                let tag = unsafe { sender.tag() };
                let item = usize::try_from(tag).ok().and_then(|tag| ITEMS.get(tag).copied().flatten());
                if let Some((_, _, pick)) = item {
                    queue(pick);
                    if let Some(waker) = WAKER.get() {
                        waker.wake();
                    }
                }
            }
        }
    );

    pub fn install(waker: Waker) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        if MENU.with(|menu| menu.borrow().is_some()) {
            return true;
        }
        let app = NSApplication::sharedApplication(mtm);
        let Some(bar) = (unsafe { app.mainMenu() }) else {
            return false;
        };
        let _ = WAKER.set(waker);
        // The system adds "Show Tab Bar" to a menu called View. This app has one window.
        NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);

        let target: Retained<Target> = unsafe { msg_send_id![super(mtm.alloc::<Target>().set_ivars(())), init] };
        let object: &AnyObject = &target;
        let menu = unsafe { NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str("View")) };
        // The items are greyed out by `show`, not by asking the target about each one.
        unsafe { menu.setAutoenablesItems(false) };
        let mut items = Vec::new();
        for (tag, item) in ITEMS.iter().enumerate() {
            let Some((title, key, pick)) = *item else {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            };
            let (title, key) = (NSString::from_str(title), NSString::from_str(key));
            let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(mtm.alloc(), &title, Some(sel!(picked:)), &key) };
            unsafe {
                item.setTarget(Some(object));
                item.setTag(tag as isize);
            }
            menu.addItem(&item);
            items.push((pick, item));
        }
        // A menu of the bar hangs from an item of the bar. The bar shows the menu's title.
        let holder = NSMenuItem::new(mtm);
        holder.setSubmenu(Some(&menu));
        bar.addItem(&holder);
        MENU.with(|kept| {
            *kept.borrow_mut() = Some(ViewMenu {
                menu,
                items,
                _target: target,
            });
        });
        true
    }

    /// Sets each item's check mark and whether it can be chosen, as `state` says.
    pub fn show(state: impl Fn(Pick) -> (bool, bool)) {
        MENU.with(|menu| {
            let menu = menu.borrow();
            let Some(menu) = menu.as_ref() else {
                return;
            };
            for (pick, item) in &menu.items {
                let (checked, enabled) = state(*pick);
                // The state of a menu item: 1 is on, with a check mark, and 0 is off.
                unsafe {
                    item.setState(isize::from(checked));
                    item.setEnabled(enabled);
                }
            }
        });
    }

    /// The titles of the menus in the menu bar, from the left.
    pub fn bar() -> Vec<String> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Vec::new();
        };
        let Some(bar) = (unsafe { NSApplication::sharedApplication(mtm).mainMenu() }) else {
            return Vec::new();
        };
        let count = unsafe { bar.numberOfItems() };
        let menu = |at| unsafe { bar.itemAtIndex(at) }.and_then(|item| unsafe { item.submenu() });
        (0..count).map(|at| menu(at).map(|menu| unsafe { menu.title() }.to_string()).unwrap_or_default()).collect()
    }

    pub fn choose(title: &str) -> bool {
        MENU.with(|menu| {
            let menu = menu.borrow();
            let Some(menu) = menu.as_ref() else {
                return false;
            };
            let place = ITEMS.iter().position(|item| item.is_some_and(|(name, _, _)| name == title));
            let Some(place) = place else {
                return false;
            };
            unsafe { menu.menu.performActionForItemAtIndex(place as isize) };
            true
        })
    }
}
