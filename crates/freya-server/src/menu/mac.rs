//! The server's icon in the menu bar on macOS. AppKit wants the main thread; what the menu
//! shows is looked at again each time it opens and while updates are checked or downloaded.

#![allow(
    unsafe_code,
    reason = "a menu item's target and action, the menu's delegate, alerts and timers are plain \
              Objective-C calls, made on the main thread for items this owns"
)]

use std::cell::{Cell, OnceCell};

use freya_protocol::UpdateChannel;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSApplicationActivationPolicy,
    NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu, NSMenuDelegate, NSMenuItem,
    NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSWorkspace,
};
use objc2_foundation::{NSObject, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer};

use super::{Actions, UpdateMenuState, clean_line, truncate};

/// Freya's app, found by its identifier wherever it is installed.
const FREYA: &str = "io.github.alexvikman.freya";

/// The items that change.
struct Items {
    version: Retained<NSMenuItem>,
    open_freya: Retained<NSMenuItem>,
    code: Retained<NSMenuItem>,
    login: Retained<NSMenuItem>,
    update: Retained<NSMenuItem>,
    check_updates: Retained<NSMenuItem>,
    update_status: Retained<NSMenuItem>,
    channel_stable: Retained<NSMenuItem>,
    channel_nightly: Retained<NSMenuItem>,
    status_item: Retained<NSStatusItem>,
    /// Retained so the repeating run-loop timer stays alive until the process ends.
    _timer: Retained<NSTimer>,
}

struct Ivars {
    actions: Actions,
    items: OnceCell<Items>,
    last_revision: Cell<u64>,
    last_available_icon: Cell<bool>,
    /// True after the user clicked "Check for Updates…" or switched update channel.
    pending_check: Cell<bool>,
    /// True after the user started an in-app update from the menu.
    pending_install: Cell<bool>,
    /// Guards against overlapping modal alerts if the timer fires while an alert is open.
    alert_open: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `MenuTarget` has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "FreyaServerMenuTarget"]
    #[ivars = Ivars]
    struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    unsafe impl NSMenuDelegate for MenuTarget {
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _menu: &NSMenu) {
            self.refresh();
        }
    }

    impl MenuTarget {
        #[unsafe(method(openFreya:))]
        fn open_freya(&self, _sender: Option<&AnyObject>) {
            let opened = std::process::Command::new("/usr/bin/open")
                .args(["-b", FREYA])
                .spawn();
            if let Err(e) = opened {
                log::warn!("could not open Freya: {e}");
            }
        }

        #[unsafe(method(showCode:))]
        fn show_code(&self, _sender: Option<&AnyObject>) {
            if let Some(items) = self.ivars().items.get() {
                let code = self.ivars().actions.connection_code();
                items.code.setTitle(&NSString::from_str(&code));
                items.code.setHidden(false);
            }
        }

        #[unsafe(method(toggleLogin:))]
        fn toggle_login(&self, _sender: Option<&AnyObject>) {
            self.ivars().actions.toggle_start_at_login();
        }

        #[unsafe(method(checkUpdates:))]
        fn check_updates(&self, _sender: Option<&AnyObject>) {
            self.ivars().pending_check.set(true);
            self.ivars().actions.check_for_updates();
            self.refresh();
        }

        #[unsafe(method(update:))]
        fn update(&self, _sender: Option<&AnyObject>) {
            self.start_update();
        }

        #[unsafe(method(selectStable:))]
        fn select_stable(&self, _sender: Option<&AnyObject>) {
            self.select_channel(UpdateChannel::Stable);
        }

        #[unsafe(method(selectNightly:))]
        fn select_nightly(&self, _sender: Option<&AnyObject>) {
            self.select_channel(UpdateChannel::Nightly);
        }

        #[unsafe(method(updateTick:))]
        fn update_tick(&self, _timer: Option<&AnyObject>) {
            let revision = self.ivars().actions.updates.revision();
            if revision == self.ivars().last_revision.get()
                && !self.ivars().pending_check.get()
                && !self.ivars().pending_install.get()
            {
                return;
            }
            self.ivars().last_revision.set(revision);
            self.refresh();
            self.notify_if_settled();
        }

        #[unsafe(method(showLog:))]
        fn show_log(&self, _sender: Option<&AnyObject>) {
            self.ivars().actions.show_log();
        }

        #[unsafe(method(stop:))]
        fn stop(&self, _sender: Option<&AnyObject>) {
            self.ivars().actions.stop();
        }
    }
);

impl MenuTarget {
    fn select_channel(&self, channel: UpdateChannel) {
        if self.ivars().actions.update_status().channel == channel {
            return;
        }
        self.ivars().pending_check.set(true);
        self.ivars().actions.set_update_channel(channel);
        self.refresh();
    }

    fn start_update(&self) {
        self.ivars().pending_check.set(false);
        let started = self.ivars().actions.update();
        self.ivars().pending_install.set(started);
        self.refresh();
    }

    /// Shows the menu as things are now: Freya to open only when it is installed, whether the
    /// server starts at login, update status/progress/actions, and the selected update channel.
    fn refresh(&self) {
        let Some(items) = self.ivars().items.get() else {
            return;
        };
        let actions = &self.ivars().actions;
        let freya = NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(FREYA));
        items.open_freya.setHidden(freya.is_none());
        items.login.setState(if actions.starts_at_login() {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });

        let status = actions.update_status();
        let ui = UpdateMenuState::from_status(&status);
        items
            .version
            .setTitle(&NSString::from_str(&ui.version_label));
        match ui.action {
            Some((label, enabled)) => {
                items.update.setTitle(&NSString::from_str(&label));
                items.update.setEnabled(enabled);
                items.update.setHidden(false);
            }
            None => items.update.setHidden(true),
        }
        items
            .check_updates
            .setTitle(&NSString::from_str(ui.check_label));
        items.check_updates.setEnabled(ui.check_enabled);
        items.check_updates.setHidden(!ui.check_visible);
        match ui.status_line {
            Some(line) => {
                items.update_status.setTitle(&NSString::from_str(&line));
                items.update_status.setHidden(false);
            }
            None => items.update_status.setHidden(true),
        }
        items
            .channel_stable
            .setState(if ui.channel == UpdateChannel::Stable {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        items
            .channel_nightly
            .setState(if ui.channel == UpdateChannel::Nightly {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });

        let mtm = MainThreadMarker::from(self);
        if let Some(button) = items.status_item.button(mtm) {
            button.setToolTip(Some(&NSString::from_str(&ui.tooltip)));
            if self.ivars().last_available_icon.replace(ui.has_available) != ui.has_available {
                set_status_icon(&button, ui.has_available);
            }
        }
    }

    /// Presents a native alert when a user-triggered check finishes or an in-app update fails.
    fn notify_if_settled(&self) {
        if self.ivars().alert_open.get() {
            return;
        }
        let status = self.ivars().actions.update_status();
        if self.ivars().pending_check.get() {
            match status.state.as_str() {
                "checking" => return,
                "available" => {
                    self.ivars().pending_check.set(false);
                    let version = clean_line(&status.version);
                    let title = format!("Freya Server {version} is available");
                    let notes = truncate(status.notes.trim(), 400);
                    let detail = if notes.is_empty() {
                        format!("You are running version {}.", clean_line(&status.current))
                    } else {
                        format!(
                            "You are running version {}.\n\n{notes}",
                            clean_line(&status.current)
                        )
                    };
                    let primary = if status.can_install {
                        "Update Now"
                    } else {
                        "Download…"
                    };
                    if self.show_alert(&title, &detail, primary, Some("Later")) {
                        self.start_update();
                    }
                    return;
                }
                "up-to-date" => {
                    self.ivars().pending_check.set(false);
                    let detail = format!(
                        "Version {} is the latest version.",
                        clean_line(&status.current)
                    );
                    self.show_alert("Freya Server is up to date", &detail, "OK", None);
                    return;
                }
                "failed" => {
                    self.ivars().pending_check.set(false);
                    let detail = truncate(&clean_line(&status.error), 300);
                    self.show_alert("Could not check for updates", &detail, "OK", None);
                    return;
                }
                _ => {
                    self.ivars().pending_check.set(false);
                }
            }
        }
        if self.ivars().pending_install.get() {
            match status.state.as_str() {
                "downloading" => {}
                "failed" => {
                    self.ivars().pending_install.set(false);
                    let detail = truncate(&clean_line(&status.error), 300);
                    self.show_alert("Freya Server update failed", &detail, "OK", None);
                }
                _ => {
                    self.ivars().pending_install.set(false);
                }
            }
        }
    }

    /// Shows a modal `NSAlert` and returns true when the first button was clicked.
    fn show_alert(
        &self,
        title: &str,
        detail: &str,
        primary: &str,
        secondary: Option<&str>,
    ) -> bool {
        let mtm = MainThreadMarker::from(self);
        self.ivars().alert_open.set(true);
        let app = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(&NSString::from_str(detail));
        alert.addButtonWithTitle(&NSString::from_str(primary));
        if let Some(secondary) = secondary {
            alert.addButtonWithTitle(&NSString::from_str(secondary));
        }
        let response = alert.runModal();
        self.ivars().alert_open.set(false);
        response == NSAlertFirstButtonReturn
    }
}

fn set_status_icon(button: &objc2_app_kit::NSStatusBarButton, update_available: bool) {
    let symbol = if update_available {
        "music.note.house.fill"
    } else {
        "music.note.house"
    };
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&NSString::from_str("Freya Server")),
    )
    .or_else(|| {
        NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("music.note.house"),
            Some(&NSString::from_str("Freya Server")),
        )
    });
    if let Some(image) = image {
        // Drawn in the menu bar's own colors, light or dark.
        image.setTemplate(true);
        button.setImage(Some(&image));
    }
}

/// Shows the icon and runs AppKit on this thread, the main one, for as long as the server
/// runs; none when this is not the main thread, and the server goes on without it.
pub fn run(actions: Actions) -> Option<()> {
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // An icon in the menu bar, not in the Dock.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let initial_revision = actions.updates.revision();
    let target = MenuTarget::alloc(mtm).set_ivars(Ivars {
        actions,
        items: OnceCell::new(),
        last_revision: Cell::new(initial_revision),
        last_available_icon: Cell::new(false),
        pending_check: Cell::new(false),
        pending_install: Cell::new(false),
        alert_open: Cell::new(false),
    });
    // SAFETY: NSObject's own initializer.
    let target: Retained<MenuTarget> = unsafe { msg_send![super(target), init] };

    let menu = NSMenu::new(mtm);
    // Manage enabled state explicitly so status items and busy actions stay disabled.
    menu.setAutoenablesItems(false);
    let make_item = |parent: &NSMenu, title: &str, action: Option<Sel>| {
        // SAFETY: a new item with a title, and an action `MenuTarget` answers.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                action,
                &NSString::from_str(""),
            )
        };
        if action.is_some() {
            // SAFETY: the target lives as long as the menu, until the server stops.
            unsafe { item.setTarget(Some(&target)) };
        } else {
            item.setEnabled(false);
        }
        parent.addItem(&item);
        item
    };
    make_item(&menu, "Freya Server is running", None);
    let version = make_item(&menu, concat!("Version ", env!("CARGO_PKG_VERSION")), None);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let open_freya = make_item(&menu, "Open Freya", Some(sel!(openFreya:)));
    make_item(&menu, "Show Connection Code", Some(sel!(showCode:)));
    let code = make_item(&menu, "", None);
    code.setHidden(true);
    let login = make_item(&menu, "Start at Login", Some(sel!(toggleLogin:)));
    make_item(&menu, "Show Log", Some(sel!(showLog:)));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let update = make_item(&menu, "Update…", Some(sel!(update:)));
    update.setHidden(true);
    let check_updates = make_item(&menu, "Check for Updates…", Some(sel!(checkUpdates:)));
    let update_status = make_item(&menu, "", None);
    update_status.setHidden(true);

    let channel_item = make_item(&menu, "Update Channel", None);
    channel_item.setEnabled(true);
    let channel_menu = NSMenu::new(mtm);
    channel_menu.setAutoenablesItems(false);
    let channel_stable = make_item(&channel_menu, "Stable", Some(sel!(selectStable:)));
    let channel_nightly = make_item(&channel_menu, "Nightly", Some(sel!(selectNightly:)));
    channel_item.setSubmenu(Some(&channel_menu));

    menu.addItem(&NSMenuItem::separatorItem(mtm));
    make_item(&menu, "Stop Server", Some(sel!(stop:)));

    let status_item =
        NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = status_item.button(mtm) {
        set_status_icon(&button, false);
    }
    status_item.setMenu(Some(&menu));

    // SAFETY: `target` implements `updateTick:` and lives until process exit; adding to
    // `NSRunLoopCommonModes` keeps download progress refreshing even while the menu is open.
    let timer = unsafe {
        let timer = NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
            0.5,
            &target,
            sel!(updateTick:),
            None,
            true,
        );
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        timer
    };

    let _ = target.ivars().items.set(Items {
        version,
        open_freya,
        code,
        login,
        update,
        check_updates,
        update_status,
        channel_stable,
        channel_nightly,
        status_item,
        _timer: timer,
    });
    target.refresh();
    menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    app.run();
    Some(())
}
