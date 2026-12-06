//! The menu-bar item: how a windowless macOS build is reached once its browser tab is closed.
//!
//! `LSUIElement` is what stops the Dock drawing an icon for this process (`crates/bundle`), and an
//! app with no Dock icon and no window is an app with nowhere on the desktop to click. The panel is
//! still served — the address is printed, and the address works — but nothing on the desktop says
//! so, and the only way out is a row at the foot of a page the browser may have been closed on. A
//! status item is the platform's own answer to that shape of program, and this module is the whole
//! of it: one item, one menu, and a slice of the run loop.
//!
//! **The pump is the design, not a detail.** This process is a server whose main thread waits,
//! twenty times a second, for a stop request ([`crate::stop`]). A status item is drawn by the window
//! server but *clicked* through the application's event queue, so an item that is created and never
//! given the run loop is an icon that shows and does nothing — the worst kind of interface, because
//! it looks like one. Handing the loop a slice inside that wait is what lets the two coexist without
//! moving the wait to another thread: AppKit is main-thread-only, and this process's main thread is
//! already the one doing the waiting.
//!
//! **Two rows, and both of them already existed.** `Open deepnest` is the page this run serves, the
//! same URL `main` hands the browser at startup; `Quit deepnest` calls [`crate::stop::ask`], which
//! is what Ctrl-C, `SIGTERM` and the panel's quit row call, so the apps behind it are run down in
//! the order [`crate::stop::run_down`] fixes instead of dying with the process. A menu with a third
//! way to exit would be a second thing to keep in step with the first, and the point of an icon is
//! to be another way in — not another way of doing something differently.
//!
//! **The icon is a system symbol, not a picture.** Symbol images are monochrome by construction and
//! invert with the menu bar, so a template image is right in both appearances and no asset has to be
//! drawn, shipped, and kept in step with the app icon. The name is [`SYMBOL`]; a system too old to
//! resolve it falls back to the app's initial rather than to nothing, because an item with no
//! picture and no title is an invisible gap in the menu bar.
//!
//! What cannot be tested here is what the window server draws. The rows below are data so that the
//! one claim worth checking — a way in, a way out, and Quit where a person looks for it — is a test
//! that needs no status item; a test that made one would put an icon in the menu bar of every
//! machine running the suite, and would need a window server the CI runner may not have.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_core_foundation::{kCFRunLoopDefaultMode, CFRunLoop};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};

use crate::open::{Desktop, Opener};
use crate::stop;

/// The system symbol the item draws.
///
/// A box, because that is what this program makes. It is a name from the system's own catalogue
/// rather than a path to a file: the catalogue ships with macOS, draws at the menu bar's weight, and
/// carries the template flag itself when asked to.
pub const SYMBOL: &str = "shippingbox";

/// The initial drawn when the symbol cannot be resolved.
///
/// Reached on a macOS older than the catalogue entry, which the bundle's own minimum version is
/// meant to make impossible — this is what happens if it is not, and it is deliberately dull: a
/// plain letter still opens the menu, and an invisible item still does not.
const FALLBACK_TITLE: &str = "dn";

/// How long one turn of the run loop is given, in seconds.
///
/// The wait that calls [`Menubar::pump`] looks at the stop flag every fifty milliseconds, so a slice
/// longer than that would be time the request went unread; a shorter one would return before the
/// loop had anything to dispatch. One poll interval is the only value that is both.
const SLICE: f64 = 0.05;

/// One row of the menu.
///
/// A value rather than three calls in a row, so that what the menu offers can be asserted without
/// building one: see the module note on what a test may not touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// Hand the panel to the browser.
    Open,
    /// A divider, so Quit is not read as another way of opening.
    Separator,
    /// Ask this process to stop, the way every other caller asks.
    Quit,
}

/// The menu, top to bottom.
pub const ROWS: [Row; 3] = [Row::Open, Row::Separator, Row::Quit];

impl Row {
    /// The title the menu draws, or `None` for the divider.
    pub fn title(self) -> Option<&'static str> {
        match self {
            Row::Open => Some("Open deepnest"),
            Row::Separator => None,
            Row::Quit => Some("Quit deepnest"),
        }
    }

    /// The key that activates the row while the menu is open, as AppKit spells one.
    ///
    /// No modifier: a menu-bar menu takes a bare key for as long as it is tracking, which is what
    /// makes `O` and `Q` mean this menu and nothing else.
    pub fn key(self) -> Option<&'static str> {
        match self {
            Row::Open => Some("o"),
            Row::Separator => None,
            Row::Quit => Some("q"),
        }
    }

    /// The selector the row sends, or `None` for the divider.
    fn selector(self) -> Option<Sel> {
        match self {
            Row::Open => Some(sel!(openPanel:)),
            Row::Separator => None,
            Row::Quit => Some(sel!(quitDeepnest:)),
        }
    }
}

/// What the two rows have to reach: the panel's address, and the stop request.
///
/// AppKit holds a target **unretained**, which is why `setTarget` is `unsafe` and why [`Menubar`]
/// keeps this object alive for as long as the menu can be opened.
struct TargetIvars {
    url: Retained<NSString>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DeepnestMenuTarget"]
    #[ivars = TargetIvars]
    struct Target;

    impl Target {
        /// `Open deepnest`: the same opener `main` hands the URL to at startup.
        #[unsafe(method(openPanel:))]
        fn open_panel(&self, _sender: &AnyObject) {
            let url = self.ivars().url.to_string();
            // A browser that will not take the URL is one line, as it is at startup: the panel is
            // this program's whole interface, and the address is still in the menu label's program.
            if let Err(error) = Desktop.open(&url) {
                eprintln!("deepnest: {error}");
            }
        }

        /// `Quit deepnest`: record the request, exactly as a signal or the panel's row does.
        ///
        /// Not `NSApplication::terminate`, which would end the process without running anything
        /// down and leave every app this run started behind it.
        #[unsafe(method(quitDeepnest:))]
        fn quit_deepnest(&self, _sender: &AnyObject) {
            stop::ask();
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker, url: &str) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars {
            url: NSString::from_str(url),
        });
        unsafe { msg_send![super(this), init] }
    }
}

/// A status item that is on screen for as long as this value is alive.
///
/// Dropping it removes the item, because `NSStatusItem` is removed when it is released — so the
/// lifetime of this value is the lifetime of the icon, and holding it in `main` is what keeps the
/// icon there for the run.
pub struct Menubar {
    /// Held though never read again: releasing it is what takes the icon away.
    _item: Retained<NSStatusItem>,
    /// Held because AppKit does not retain a menu item's target.
    _target: Retained<Target>,
}

impl Menubar {
    /// Put the item in the menu bar, or say that this is not a session that has one.
    ///
    /// `None` is not a failure to report: it means the call is not on the main thread, which in this
    /// binary would be a programming error, or that the platform gave no button for the item, which
    /// on a session with no window server — a container, an SSH login — is the truth. Either way the
    /// process keeps running and keeps serving; what it loses is the desktop's way back to it.
    pub fn install(url: &str) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;

        // The bundle's `LSUIElement` already says this, and a binary started from a terminal is not
        // in a bundle: setting it here is what makes the two runs behave the same, so a development
        // build does not put a Dock icon on the machine of whoever is testing it.
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        let target = Target::new(mtm, url);
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let button = item.button(mtm)?;

        match NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(SYMBOL),
            Some(&NSString::from_str("deepnest")),
        ) {
            Some(image) => {
                // Template: the menu bar decides the colour, so the icon is right in both
                // appearances and in the lighter bar a full-screen app can ask for.
                image.setTemplate(true);
                button.setImage(Some(&image));
            }
            None => button.setTitle(&NSString::from_str(FALLBACK_TITLE)),
        }

        let menu = NSMenu::new(mtm);
        for row in ROWS {
            let item = match (row.title(), row.selector(), row.key()) {
                (Some(title), Some(selector), Some(key)) => unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        mtm.alloc(),
                        &NSString::from_str(title),
                        Some(selector),
                        &NSString::from_str(key),
                    )
                },
                // A row with no title, no action or no key is a row that does nothing, which is
                // what a divider is. Written as the fallback rather than as a second list of
                // separators, so the two cannot disagree.
                _ => NSMenuItem::separatorItem(mtm),
            };
            // Sound because `target` is owned by the `Menubar` this item is installed into, and
            // outlives it: AppKit is told who to call, not given a reference it keeps alive.
            unsafe { item.setTarget(Some(&*target)) };
            menu.addItem(&item);
        }
        item.setMenu(Some(&menu));

        Some(Self {
            _item: item,
            _target: target,
        })
    }

    /// Give the application's run loop one turn, so a click on the item is dispatched.
    ///
    /// Called from the wait in `main`; see the module note on why the wait pumps instead of the
    /// process calling `NSApplication::run`, which would take the thread this binary's main loop
    /// needs.
    pub fn pump(&self) {
        // The default mode is a static from the framework's own headers, so it is present whenever
        // there is a run loop to run; the arm is for the case where the platform answers nothing.
        if let Some(mode) = unsafe { kCFRunLoopDefaultMode } {
            let _ = CFRunLoop::run_in_mode(Some(mode), SLICE, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_offers_a_way_in_and_a_way_out() {
        assert_eq!(ROWS, [Row::Open, Row::Separator, Row::Quit]);
        assert_eq!(Row::Open.title(), Some("Open deepnest"));
        assert_eq!(Row::Quit.title(), Some("Quit deepnest"));
        assert_eq!(Row::Separator.title(), None);
    }

    /// Quit is the last row because that is where a person looks for it, and it is below a divider
    /// so that it is not read as another way of opening the panel. Both are claims the README makes.
    #[test]
    fn quit_is_the_last_row_and_a_divider_separates_it() {
        let last = *ROWS.last().expect("the menu has rows");
        assert_eq!(last, Row::Quit);
        assert_eq!(ROWS[ROWS.len() - 2], Row::Separator);
    }

    /// A row that acts carries a title and a key, and no two rows answer to the same key — a menu
    /// where `q` opened the panel would be one where the two rows disagree about what it means.
    #[test]
    fn every_row_that_acts_has_one_key_and_the_keys_differ() {
        let mut seen: Vec<&'static str> = Vec::new();
        for row in ROWS {
            match (row.title(), row.key()) {
                (Some(title), Some(key)) => {
                    assert!(!title.is_empty(), "a row with a key has a title");
                    assert_eq!(
                        key.chars().count(),
                        1,
                        "{title}'s key is one character, which is what AppKit takes"
                    );
                    assert!(!seen.contains(&key), "two rows answer to `{key}`");
                    seen.push(key);
                }
                (None, None) => {}
                (title, key) => panic!("row is half a row: {title:?} / {key:?}"),
            }
        }
        assert_eq!(seen.len(), 2, "the menu has two rows that act");
    }

    /// The symbol names an entry in the system's catalogue; a path would mean an asset, and the
    /// point of a symbol is that there is none to ship.
    #[test]
    fn the_symbol_is_a_catalogue_name_not_a_file() {
        assert!(!SYMBOL.is_empty());
        assert!(
            !SYMBOL.contains('/') && !SYMBOL.contains('.'),
            "`{SYMBOL}` looks like a path, not a symbol name"
        );
        assert!(SYMBOL.is_ascii());
    }
}
