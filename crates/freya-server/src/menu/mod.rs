//! The server's icon: in the menu bar on macOS, in the notification area on Windows. It shows
//! that the server runs, and its version, with Freya to open where it is installed, a code for
//! a new device, starting at login, checking for and installing updates, the log, and stopping.
//! The menu runs on the main thread; the server's work goes on the others.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use freya_protocol::{ServerControl, ServerUpdate, UpdateChannel};

use crate::Service;
use crate::accounts::Accounts;
use crate::updates::Updates;

/// What the menu's items do and show.
pub struct Actions {
    /// Stops the server, as Ctrl-C does.
    pub stop: Sender<()>,
    pub log: PathBuf,
    pub service: Arc<Service>,
    pub accounts: Arc<Accounts>,
    pub updates: Arc<Updates>,
}

/// Platform-independent view of the server's update state for the menu bar / system tray.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdateMenuState {
    /// Disabled version heading, e.g. "Version 0.5.4" or "Version nightly-abcdef1".
    pub version_label: String,
    /// Tooltip for the status bar / tray icon.
    pub tooltip: String,
    /// Whether an update is currently ready to install/download.
    pub has_available: bool,
    /// Primary update action item when an update is available, downloading, or installed:
    /// `(label, enabled)`.
    pub action: Option<(String, bool)>,
    /// Label for the check-for-updates item.
    pub check_label: &'static str,
    /// Whether the check-for-updates item is clickable.
    pub check_enabled: bool,
    /// Whether the check-for-updates item is shown (hidden while downloading/restarting).
    pub check_visible: bool,
    /// Optional disabled status line (e.g. "Up to Date" or "Update Failed: …").
    pub status_line: Option<String>,
    /// Active update channel.
    pub channel: UpdateChannel,
}

impl UpdateMenuState {
    pub(crate) fn from_status(status: &ServerUpdate) -> Self {
        let version_label = if status.current.is_empty() {
            concat!("Version ", env!("CARGO_PKG_VERSION")).to_owned()
        } else {
            format!("Version {}", clean_line(&status.current))
        };
        let version = clean_line(&status.version);
        let pct = (status.progress.clamp(0.0, 1.0) * 100.0).round() as u32;
        let (tooltip, action, check_label, check_enabled, check_visible, status_line) =
            match status.state.as_str() {
                "checking" => (
                    "Freya Server — Checking for updates…".to_owned(),
                    None,
                    "Checking for Updates…",
                    false,
                    true,
                    None,
                ),
                "available" => {
                    let action_label = if status.can_install {
                        format!("Update to {version}…")
                    } else {
                        format!("Download {version}…")
                    };
                    (
                        format!("Freya Server — Update {version} available"),
                        Some((action_label, true)),
                        "Check for Updates…",
                        true,
                        true,
                        None,
                    )
                }
                "downloading" => (
                    format!("Freya Server — Updating to {version} ({pct}%)…"),
                    Some((format!("Updating to {version} ({pct}%)…"), false)),
                    "Check for Updates…",
                    false,
                    false,
                    None,
                ),
                "installed" => (
                    format!("Freya Server — Restarting to {version}…"),
                    Some((format!("Restarting to {version}…"), false)),
                    "Check for Updates…",
                    false,
                    false,
                    None,
                ),
                "up-to-date" => (
                    "Freya Server".to_owned(),
                    None,
                    "Check for Updates…",
                    true,
                    true,
                    Some("Up to Date".to_owned()),
                ),
                "failed" => {
                    let detail = truncate(&clean_line(&status.error), 56);
                    let line = if detail.is_empty() {
                        "Update Failed".to_owned()
                    } else {
                        format!("Update Failed: {detail}")
                    };
                    (
                        "Freya Server".to_owned(),
                        None,
                        "Check for Updates…",
                        true,
                        true,
                        Some(line),
                    )
                }
                _ => (
                    "Freya Server".to_owned(),
                    None,
                    "Check for Updates…",
                    true,
                    true,
                    None,
                ),
            };
        Self {
            version_label,
            tooltip,
            has_available: status.state == "available",
            action,
            check_label,
            check_enabled,
            check_visible,
            status_line,
            channel: status.channel,
        }
    }
}

impl Actions {
    fn starts_at_login(&self) -> bool {
        self.service.settings().is_ok_and(|s| s.start_at_login)
    }

    fn toggle_start_at_login(&self) {
        let Ok(mut settings) = self.service.settings() else {
            return;
        };
        settings.start_at_login = !settings.start_at_login;
        if let Err(e) = self.service.set_settings(&settings) {
            log::warn!("could not change how the server starts: {e}");
        }
    }

    /// A new connection code, for a device to type, as the menu shows it.
    fn connection_code(&self) -> String {
        let (code, lasts) = self.accounts.connection_code();
        format!("Code {code}, for {} minutes", lasts.as_secs().div_ceil(60))
    }

    /// Current update status snapshot.
    fn update_status(&self) -> ServerUpdate {
        self.updates.snapshot()
    }

    /// Checks for updates now (user-initiated).
    fn check_for_updates(&self) {
        self.updates.check_now();
    }

    /// Switches update channel, persists it, and checks for updates on that channel.
    fn set_update_channel(&self, channel: UpdateChannel) {
        self.updates.set_channel_now(channel);
    }

    /// Installs the update offered, or opens its verified release page where the server cannot
    /// install itself. Returns true when an in-app self-install started.
    fn update(&self) -> bool {
        match self.updates.install_or_page() {
            Some(page) => {
                if is_release_page(&page) {
                    open(page.as_ref());
                } else {
                    log::warn!("did not open an update page with an unexpected address");
                }
                false
            }
            None => self.updates.snapshot().state == "downloading",
        }
    }

    fn show_log(&self) {
        open(self.log.as_os_str());
    }

    fn stop(&self) {
        let _ = self.stop.send(());
    }
}

/// Shows the icon and runs its menu on this thread, the main one, for as long as the server
/// runs; none when this is not the main thread, and the server goes on without it.
pub fn run(actions: Actions) -> Option<()> {
    #[cfg(target_os = "macos")]
    return mac::run(actions);
    #[cfg(windows)]
    return windows::run(actions);
}

/// Whether `url` is a release page of Freya's own repository with only plain URL characters
/// safe to hand to the system opener.
pub(crate) fn is_release_page(url: &str) -> bool {
    let prefix = format!("https://github.com/{}/", freya_update::REPOSITORY);
    let plain = url
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-._~:/?#&=%+@".contains(&b));
    plain && url.starts_with(&prefix)
}

/// Strips control characters and collapses runs of whitespace to single spaces.
pub(crate) fn clean_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Truncates `text` to at most `max_chars` characters, appending an ellipsis when cut.
pub(crate) fn truncate(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let kept: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", kept.trim_end())
    } else {
        kept
    }
}

/// Hands `what`, a page or a file, to the system to open.
fn open(what: &std::ffi::OsStr) {
    #[cfg(windows)]
    let opened = shell_open(what);
    // Where macOS keeps it, not whichever `open` is first on the path.
    #[cfg(not(windows))]
    let opened = std::process::Command::new("/usr/bin/open")
        .arg(what)
        .spawn()
        .map(drop);
    if let Err(e) = opened {
        log::warn!("could not open {}: {e}", what.to_string_lossy());
    }
}

/// Opens `what` as a click on it in Windows would, with ShellExecuteW: an address in the
/// browser, a file with its program. Not through explorer.exe, which reads its argument for
/// switches and commas of its own, and opened the Documents folder for an address with a query.
#[cfg(windows)]
#[allow(unsafe_code, reason = "asks Windows to open a page or a file")]
fn shell_open(what: &std::ffi::OsStr) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = what.encode_wide().chain([0]).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain([0]).collect();
    // SAFETY: valid wide strings that outlive the call; no window, folder or parameters.
    let done = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    // Above 32 when it worked, as ShellExecuteW says.
    if done as usize > 32 {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "ShellExecuteW said {}",
            done as usize
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_page_accepts_only_plain_freya_github_urls() {
        assert!(is_release_page(
            "https://github.com/alexvikman/freya/releases/tag/v0.5.5"
        ));
        assert!(!is_release_page("https://evil.example/v0.5.5"));
        assert!(!is_release_page(
            "http://github.com/alexvikman/freya/releases/tag/v0.5.5"
        ));
        assert!(!is_release_page(
            "https://github.com/alexvikman/freya/releases/tag/v0.5.5 --evil"
        ));
        assert!(!is_release_page(
            "https://github.com/alexvikman/freya/releases/tag/v0.5.5\n"
        ));
        assert!(!is_release_page("file:///etc/passwd"));
    }

    #[test]
    fn update_menu_state_covers_all_lifecycle_states() {
        let base = ServerUpdate {
            state: "idle".into(),
            current: "0.5.4".into(),
            version: String::new(),
            notes: String::new(),
            progress: 0.0,
            error: String::new(),
            can_install: true,
            page: String::new(),
            channel: UpdateChannel::Stable,
        };

        let idle = UpdateMenuState::from_status(&base);
        assert_eq!(idle.version_label, "Version 0.5.4");
        assert!(idle.action.is_none());
        assert!(idle.check_visible && idle.check_enabled);
        assert_eq!(idle.check_label, "Check for Updates…");
        assert!(!idle.has_available);

        let checking = UpdateMenuState::from_status(&ServerUpdate {
            state: "checking".into(),
            ..base.clone()
        });
        assert_eq!(checking.check_label, "Checking for Updates…");
        assert!(checking.check_visible && !checking.check_enabled);

        let available = UpdateMenuState::from_status(&ServerUpdate {
            state: "available".into(),
            version: "0.5.5".into(),
            can_install: true,
            ..base.clone()
        });
        assert!(available.has_available);
        assert_eq!(available.action, Some(("Update to 0.5.5…".into(), true)));
        assert!(available.tooltip.contains("0.5.5"));

        let manual = UpdateMenuState::from_status(&ServerUpdate {
            state: "available".into(),
            version: "0.5.5".into(),
            can_install: false,
            ..base.clone()
        });
        assert_eq!(manual.action, Some(("Download 0.5.5…".into(), true)));

        let downloading = UpdateMenuState::from_status(&ServerUpdate {
            state: "downloading".into(),
            version: "0.5.5".into(),
            progress: 0.424,
            ..base.clone()
        });
        assert_eq!(
            downloading.action,
            Some(("Updating to 0.5.5 (42%)…".into(), false))
        );
        assert!(!downloading.check_visible);

        let installed = UpdateMenuState::from_status(&ServerUpdate {
            state: "installed".into(),
            version: "nightly-abcdef1".into(),
            current: "nightly-1111111".into(),
            channel: UpdateChannel::Nightly,
            ..base.clone()
        });
        assert_eq!(installed.version_label, "Version nightly-1111111");
        assert_eq!(
            installed.action,
            Some(("Restarting to nightly-abcdef1…".into(), false))
        );
        assert_eq!(installed.channel, UpdateChannel::Nightly);

        let up_to_date = UpdateMenuState::from_status(&ServerUpdate {
            state: "up-to-date".into(),
            ..base.clone()
        });
        assert_eq!(up_to_date.status_line.as_deref(), Some("Up to Date"));
        assert!(up_to_date.check_enabled);

        let failed = UpdateMenuState::from_status(&ServerUpdate {
            state: "failed".into(),
            error: "network\nerror".into(),
            ..base
        });
        assert_eq!(
            failed.status_line.as_deref(),
            Some("Update Failed: network error")
        );
        assert!(failed.check_enabled);
    }
}
