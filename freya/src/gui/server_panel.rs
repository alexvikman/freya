//! The server the library is on, as the user chooses it: this computer's, or one on another
//! computer that they find on the network or type in, prove with the connection code its
//! computer shows, and log in to in the browser, its certificate pinned; and the account this computer is connected to, its password changed in
//! the browser too. Asking the network happens on threads, so the window never waits for it.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime};

use freya_client::{Found, Http, Login, Pin};
use std::path::{Path, PathBuf};

use freya_protocol::{
    AccountInfo, Claim, FolderListing, Remote, Role, ServerControl, ServerFound, UserInfo,
};
use slint_interpreter::{Struct, Value};

use super::page_proxy::{ADDRESS, Heard, PageProxy};
use super::skin_state::{ModelRows, string};

/// The most servers found that are shown: a device on the network answering for many cannot
/// fill the list.
const MOST_FOUND: usize = 32;

/// How long Freya listens for servers answering on the network.
const FINDING: Duration = Duration::from_millis(1500);

/// How long the client waits for a server to finish restarting after an update before reporting
/// a timeout error.
const SERVER_RESTART_TIMEOUT: Duration = Duration::from_secs(90);

/// A server the user is logging in to, its certificate taken to pin.
struct Pending {
    pin: Pin,
    name: String,
}

/// Freya Server on this computer, to log in to: the server, its certificate's fingerprint,
/// and, while it is not adopted, the ticket of its claim.
type ThisComputer = (Pending, String, Option<(String, Claim)>);

/// What a thread came back with.
enum Done {
    Found(Vec<Found>),
    Certificate(Result<(Pending, String), String>),
    /// Whether the server with this certificate knew the code typed, and what this device may
    /// do with it: adopt or join the server, with the ticket for that page.
    Verified(Vec<u8>, Result<Option<(String, Claim)>, String>),
    /// The server's users, for an admin.
    Users(Result<Vec<UserInfo>, String>),
    /// A user invited, and the code they join with, until when; or why not.
    Invited(Result<(String, String, SystemTime), String>),
    /// A user taken away, or why not.
    Removed(Result<(), String>),
    /// How updating the server goes, for an admin.
    Update(Result<freya_protocol::ServerUpdate, String>),
    /// Freya Server on this computer, as its folder makes it known: proved, and what this
    /// device may do with it.
    ThisComputer(Result<ThisComputer, String>),
    /// About how large a backup is.
    BackupSize(Result<u64, String>),
    /// A backup started, or why not.
    BackupStarted(Result<(), String>),
    /// A backup checked and to be taken in as the server starts again, or why not.
    Restored(Result<(), String>),
    /// What the users made, exported to a file; or why not.
    Exported(Result<PathBuf, String>),
    /// An export taken in, and what it took; or why not.
    Imported(Result<freya_protocol::ImportSummary, String>),
}

/// A server the user logged in to, for the app to show the library of.
pub struct Chosen {
    pub pin: Pin,
    pub name: String,
    pub tokens: freya_client::Granted,
}

pub struct ServerPanel {
    finding: bool,
    found: Vec<Found>,
    /// While logging in: the server, its certificate's fingerprint, whether Freya is asking it
    /// now, and what went wrong.
    login: Option<Pending>,
    login_fingerprint: String,
    login_busy: bool,
    login_error: String,
    /// Whether the server chosen proved it knows the connection code, or is the one this
    /// computer knew already, by its certificate.
    login_verified: bool,
    known_certificate: Option<Vec<u8>>,
    /// What the code typed lets this device do instead of logging in: adopt the server, or
    /// join it as the user invited, with the ticket for the page.
    claim: Option<(String, Claim)>,
    /// The server's users, for an admin; the code a user was just invited with, whom for, and
    /// until when; and why inviting or taking one away failed.
    users: Vec<UserInfo>,
    invite: Option<(String, String, SystemTime)>,
    invite_error: String,
    /// How updating the server goes, for an admin, and when that was read.
    update: Option<freya_protocol::ServerUpdate>,
    update_read: Option<std::time::Instant>,
    /// Target version while an update is downloading/installing, so a fast restart that jumps
    /// straight from "downloading" to the new server's "idle" (or disconnects before an
    /// "installed" poll) still transitions cleanly to "restarting" / "updated".
    updating_to: Option<String>,
    /// Target version and start time while waiting for the server to finish restarting into an
    /// installed update, so a brief disconnect during restart is shown as "restarting".
    restarting_to: Option<(String, std::time::Instant)>,
    /// The connection code shown on this computer, for a new device, and until when; why
    /// none could be made.
    connection_code: Option<(String, SystemTime)>,
    connection_code_error: String,
    /// While the login page or the password page is open in the browser.
    login_waiting: bool,
    password_waiting: bool,
    /// The account and the server, as last read, and whether they want reading again.
    account: Option<AccountInfo>,
    info: Option<ServerFound>,
    fingerprint: String,
    refresh_wanted: bool,
    password_error: String,
    /// The server's pages in the browser, once opened, and what happens there.
    proxy: Option<PageProxy>,
    heard: (Sender<Heard>, Receiver<Heard>),
    /// While choosing a folder among the server's: the folder shown and those in it.
    browse: Option<FolderListing>,
    /// What the folder is chosen for: "music", "backup" (where a backup goes) or "restore" (a
    /// backup to restore, among the files).
    browse_purpose: &'static str,
    /// The folder a backup goes to, and the backup to restore, as chosen.
    backup_folder: Option<PathBuf>,
    restore_file: Option<PathBuf>,
    backup_size: Option<u64>,
    backup_error: String,
    restoring: bool,
    restore_error: String,
    /// While exporting or importing, and how it went.
    transferring: bool,
    transfer_detail: String,
    pub browse_backups: ModelRows,
    done: (Sender<Done>, Receiver<Done>),
    pub device_rows: ModelRows,
    pub found_rows: ModelRows,
    pub user_rows: ModelRows,
    pub browse_rows: ModelRows,
    pub browse_places: ModelRows,
}

impl ServerPanel {
    pub fn new() -> Self {
        Self {
            finding: false,
            found: Vec::new(),
            login: None,
            login_fingerprint: String::new(),
            login_busy: false,
            login_error: String::new(),
            login_verified: false,
            known_certificate: None,
            claim: None,
            users: Vec::new(),
            invite: None,
            invite_error: String::new(),
            update: None,
            update_read: None,
            updating_to: None,
            restarting_to: None,
            connection_code: None,
            connection_code_error: String::new(),
            login_waiting: false,
            password_waiting: false,
            account: None,
            info: None,
            fingerprint: String::new(),
            refresh_wanted: false,
            password_error: String::new(),
            proxy: None,
            heard: channel(),
            browse: None,
            done: channel(),
            device_rows: ModelRows::new(),
            user_rows: ModelRows::new(),
            found_rows: ModelRows::new(),
            browse_rows: ModelRows::new(),
            browse_purpose: "music",
            backup_folder: None,
            restore_file: None,
            backup_size: None,
            backup_error: String::new(),
            restoring: false,
            restore_error: String::new(),
            transferring: false,
            transfer_detail: String::new(),
            browse_backups: ModelRows::new(),
            browse_places: ModelRows::new(),
        }
    }

    /// Runs `work` on a thread, its answer taken in by [`Self::poll`].
    fn spawn(&self, work: impl FnOnce() -> Done + Send + 'static) {
        let tell = self.done.0.clone();
        let started = std::thread::Builder::new()
            .name("freya-server-panel".into())
            .spawn(move || {
                let _ = tell.send(work());
            });
        if let Err(e) = started {
            log::warn!("could not ask the network: {e}");
        }
    }

    /// Looks for servers on the network.
    pub fn find(&mut self) {
        if self.finding {
            return;
        }
        self.finding = true;
        self.spawn(|| Done::Found(freya_client::find_servers(FINDING)));
    }

    /// Starts logging in to the `index`th server found.
    pub fn choose_found(&mut self, index: usize) {
        if let Some(found) = self.found.get(index) {
            let (address, name) = (found.address, found.server.name.clone());
            let claimed = found.server.fingerprint.clone();
            self.take_certificate(Ok(address), name, Some(claimed));
        }
    }

    /// Starts logging in to the server at `typed`: "mini.local", "192.168.1.20:47475".
    pub fn choose_address(&mut self, typed: &str) {
        if self.login_busy {
            return;
        }
        let typed = typed.trim().to_owned();
        self.login_busy = true;
        self.login_error.clear();
        self.spawn(move || {
            let address = freya_client::resolve(&typed);
            Done::Certificate(certificate(address, typed, None))
        });
    }

    /// Takes the certificate of the server at `address`, which said it has the one of
    /// `claimed` when it was found.
    fn take_certificate(
        &mut self,
        address: Result<SocketAddr, String>,
        name: String,
        claimed: Option<String>,
    ) {
        if self.login_busy {
            return;
        }
        self.login_busy = true;
        self.login_error.clear();
        self.spawn(move || Done::Certificate(certificate(address, name, claimed)));
    }

    /// Starts logging in to Freya Server on this computer, as to any other, without a code
    /// typed: its certificate, and while it is not adopted the code it is adopted with, are read
    /// from its folder, which only its computer's user can read.
    pub fn choose_this_computer(&mut self) {
        if self.login_busy {
            return;
        }
        self.login_busy = true;
        self.login_error.clear();
        self.spawn(|| Done::ThisComputer(this_computer()));
    }

    /// The certificate of the server this computer uses, once it knew it: one that gives the
    /// same is known without a code, at whatever address.
    pub fn set_known(&mut self, certificate: Option<Vec<u8>>) {
        self.known_certificate = certificate;
    }

    /// Asks the server chosen to prove it knows the connection code `typed`.
    pub fn verify_code(&mut self, typed: &str) {
        let Some(pin) = self.login.as_ref().map(|pending| pending.pin.clone()) else {
            return;
        };
        if self.login_busy {
            return;
        }
        let typed = typed.to_owned();
        self.login_busy = true;
        self.login_error.clear();
        self.spawn(move || {
            let verified = freya_client::verify_server(&pin, &typed);
            Done::Verified(pin.certificate, verified)
        });
    }

    /// Shows a new connection code for a device to type, made by the server on this computer.
    pub fn show_connection_code(&mut self, remote: Option<&Remote<Http>>) {
        let Some(remote) = remote else {
            self.connection_code_error = "Freya is not connected to its server.".into();
            return;
        };
        match remote.0.connection_code() {
            Ok((code, lasts)) => {
                self.connection_code =
                    Some((freya_protocol::show_code(&code), SystemTime::now() + lasts));
                self.connection_code_error.clear();
            }
            Err(e) => {
                log::warn!("could not make a connection code: {e}");
                self.connection_code_error = format!("No code could be made: {e}");
            }
        }
    }

    /// The server's pages in the browser, opened the first time.
    fn proxy(&mut self) -> Result<&PageProxy, String> {
        if self.proxy.is_none() {
            let proxy = PageProxy::start(self.heard.0.clone()).map_err(|e| {
                format!("Freya could not open the server's pages at {ADDRESS}: {e}")
            })?;
            self.proxy = Some(proxy);
        }
        self.proxy
            .as_ref()
            .ok_or_else(|| "Freya could not open the server's pages.".to_owned())
    }

    /// Opens the login page of the server chosen in the browser; Freya is logged in once the
    /// user is there.
    pub fn log_in(&mut self) {
        let Some(pin) = self.login.as_ref().map(|pending| pending.pin.clone()) else {
            return;
        };
        if !self.login_verified {
            return;
        }
        self.login_error.clear();
        let claim = self.claim.clone();
        let page = match self.proxy() {
            Ok(proxy) => {
                let login = Login::new(&proxy.callback());
                // Adopting or joining the server: its page logs in too.
                let ticket = claim.map(|(ticket, _)| ticket);
                proxy.claim(Http::pinned(pin), login, ticket)
            }
            Err(e) => {
                self.login_error = e;
                return;
            }
        };
        crate::update::open_page_privately(&page);
        self.login_waiting = true;
    }

    pub fn cancel_login(&mut self) {
        if let Some(proxy) = &self.proxy {
            proxy.cancel_login();
        }
        self.login = None;
        self.login_verified = false;
        self.claim = None;
        self.login_busy = false;
        self.login_waiting = false;
        self.login_error.clear();
    }

    /// Takes in what the threads came back with; a server the user logged in to.
    pub fn poll(&mut self) -> Option<Chosen> {
        while let Ok(done) = self.done.1.try_recv() {
            match done {
                Done::Found(mut found) => {
                    self.finding = false;
                    found.truncate(MOST_FOUND);
                    self.found = found;
                }
                Done::Certificate(Ok((pending, fingerprint))) => {
                    self.login_busy = false;
                    self.login_fingerprint = fingerprint;
                    self.login_verified =
                        self.known_certificate.as_ref() == Some(&pending.pin.certificate);
                    self.login = Some(pending);
                }
                Done::Verified(certificate, verified) => {
                    self.login_busy = false;
                    // Only for the server chosen now, not one chosen before it.
                    let chosen = self.login.as_ref().map(|pending| &pending.pin.certificate);
                    match verified {
                        Ok(claim) if chosen == Some(&certificate) => {
                            self.login_verified = true;
                            self.claim = claim;
                        }
                        Ok(_) => {}
                        Err(e) => self.login_error = e,
                    }
                }
                Done::Certificate(Err(e)) => {
                    self.login_busy = false;
                    self.login_error = e;
                }
                Done::Users(Ok(users)) => self.users = users,
                Done::Users(Err(e)) => log::warn!("could not read the server's users: {e}"),
                Done::Invited(Ok(invite)) => {
                    self.invite = Some(invite);
                    self.invite_error.clear();
                    self.refresh_wanted = true;
                }
                Done::Invited(Err(e)) | Done::Removed(Err(e)) => self.invite_error = e,
                Done::Removed(Ok(())) => {
                    self.invite_error.clear();
                    self.refresh_wanted = true;
                }
                Done::ThisComputer(Ok((pending, fingerprint, claim))) => {
                    self.login_busy = false;
                    self.login_fingerprint = fingerprint;
                    self.login_verified = true;
                    self.claim = claim;
                    self.login = Some(pending);
                }
                Done::ThisComputer(Err(e)) => {
                    self.login_busy = false;
                    self.login_error = e;
                }
                Done::BackupSize(Ok(size)) => self.backup_size = Some(size),
                Done::BackupSize(Err(e)) => log::debug!("could not size a backup: {e}"),
                Done::BackupStarted(Ok(())) => {}
                Done::BackupStarted(Err(e)) => self.backup_error = e,
                Done::Restored(Ok(())) => {
                    self.restoring = false;
                    self.restore_file = None;
                }
                Done::Restored(Err(e)) => {
                    self.restoring = false;
                    self.restore_error = e;
                }
                Done::Exported(done) => {
                    self.transferring = false;
                    self.transfer_detail = match done {
                        Ok(file) => format!("Exported to {}", file.display()),
                        Err(e) => format!("Could not export: {e}"),
                    };
                }
                Done::Imported(done) => {
                    self.transferring = false;
                    self.transfer_detail = match done {
                        Ok(summary) => imported_text(&summary),
                        Err(e) => format!("Could not import: {e}"),
                    };
                }
                Done::Update(result) => self.apply_update_result(result),
            }
        }
        while let Ok(heard) = self.heard.1.try_recv() {
            match heard {
                Heard::LoggedIn(Ok((pin, tokens))) => {
                    let Some(pending) = self.login.take() else {
                        continue;
                    };
                    self.cancel_login();
                    // The tokens are the server's that gave them, and go to no other chosen since.
                    if pin.as_ref() != Some(&pending.pin) {
                        log::warn!("a login came back for another server than the one chosen");
                        continue;
                    }
                    return Some(Chosen {
                        pin: pending.pin,
                        name: pending.name,
                        tokens,
                    });
                }
                Heard::LoggedIn(Err(e)) => {
                    self.login_waiting = false;
                    self.login_error = e;
                }
                Heard::PasswordChanged => {
                    self.password_waiting = false;
                    self.refresh_wanted = true;
                }
            }
        }
        None
    }

    /// Whether the account wants reading again, as after its password changed.
    pub fn take_refresh_wanted(&mut self) -> bool {
        std::mem::take(&mut self.refresh_wanted)
    }

    /// Reads the server's users again, on a thread, when the account is an admin's.
    pub fn load_users(&mut self, remote: Option<Arc<Remote<Http>>>) {
        let admin = self.account.as_ref().is_some_and(|a| a.role == Role::Admin);
        let Some(remote) = remote.filter(|_| admin) else {
            self.users.clear();
            return;
        };
        self.spawn(move || Done::Users(remote.0.users().map_err(|e| e.to_string())));
    }

    /// Applies a server update status poll result, keeping a smooth "restarting" state across
    /// the brief disconnect while the server swaps itself and boots into the new version.
    fn apply_update_result(&mut self, result: Result<freya_protocol::ServerUpdate, String>) {
        match result {
            Ok(mut update) => {
                if update.state == "downloading" && !update.version.is_empty() {
                    self.updating_to = Some(update.version.clone());
                }
                if update.state == "installed" && self.restarting_to.is_none() {
                    let target = if !update.version.is_empty() {
                        update.version.clone()
                    } else if let Some(target) = &self.updating_to {
                        target.clone()
                    } else {
                        self.update
                            .as_ref()
                            .map(|u| u.version.clone())
                            .unwrap_or_default()
                    };
                    if !target.is_empty() {
                        self.restarting_to = Some((target, std::time::Instant::now()));
                    }
                    self.updating_to = None;
                    update.state = "restarting".into();
                    update.progress = 1.0;
                    self.update = Some(update);
                    return;
                }
                if let Some((target, started)) = self.restarting_to.clone() {
                    if update.current == target {
                        self.restarting_to = None;
                        self.updating_to = None;
                        update.state = "updated".into();
                        update.version = target;
                        update.progress = 1.0;
                        self.refresh_wanted = true;
                        self.update = Some(update);
                        return;
                    }
                    if update.state == "failed" {
                        self.restarting_to = None;
                        self.updating_to = None;
                        self.update = Some(update);
                        return;
                    }
                    if started.elapsed() < SERVER_RESTART_TIMEOUT {
                        update.state = "restarting".into();
                        update.version = target;
                        update.progress = 1.0;
                        self.update = Some(update);
                        return;
                    }
                    self.restarting_to = None;
                    self.updating_to = None;
                }
                if let Some(target) = self.updating_to.clone() {
                    if update.current == target {
                        self.updating_to = None;
                        update.state = "updated".into();
                        update.version = target;
                        update.progress = 1.0;
                        self.refresh_wanted = true;
                        self.update = Some(update);
                        return;
                    }
                    if update.state != "downloading" {
                        self.updating_to = None;
                    }
                }
                // Keep the "updated" confirmation across routine background "idle" polls for the
                // same server version so an open dialog does not abruptly go blank.
                if update.state == "idle"
                    && self
                        .update
                        .as_ref()
                        .is_some_and(|u| u.state == "updated" && u.current == update.current)
                {
                    return;
                }
                self.update = Some(update);
            }
            Err(e) => {
                if self.restarting_to.is_none()
                    && let Some(target) = self.updating_to.take()
                {
                    self.restarting_to = Some((target, std::time::Instant::now()));
                }
                if let Some((target, started)) = self.restarting_to.clone() {
                    if started.elapsed() < SERVER_RESTART_TIMEOUT {
                        let current = self
                            .update
                            .as_ref()
                            .map(|u| u.current.clone())
                            .unwrap_or_default();
                        let notes = self
                            .update
                            .as_ref()
                            .map(|u| u.notes.clone())
                            .unwrap_or_default();
                        let channel = self.update.as_ref().map(|u| u.channel).unwrap_or_default();
                        self.update = Some(freya_protocol::ServerUpdate {
                            state: "restarting".into(),
                            current,
                            version: target,
                            notes,
                            progress: 1.0,
                            error: String::new(),
                            can_install: true,
                            page: String::new(),
                            channel,
                        });
                        return;
                    }
                    self.restarting_to = None;
                    let current = self
                        .update
                        .as_ref()
                        .map(|u| u.current.clone())
                        .unwrap_or_default();
                    let channel = self.update.as_ref().map(|u| u.channel).unwrap_or_default();
                    self.update = Some(freya_protocol::ServerUpdate {
                        state: "failed".into(),
                        current,
                        version: target,
                        notes: String::new(),
                        progress: 0.0,
                        error: "Timed out waiting for the server to come back after updating."
                            .into(),
                        can_install: true,
                        page: String::new(),
                        channel,
                    });
                    return;
                }
                log::debug!("could not read how updating the server goes: {e}");
                self.update = None;
            }
        }
    }

    /// Reads how updating the server goes, on a thread, when the account is an admin's: once a
    /// minute, and every two seconds while the server looks, downloads or restarts.
    pub fn load_update(&mut self, remote: Option<Arc<Remote<Http>>>) {
        let admin = self.account.as_ref().is_some_and(|a| a.role == Role::Admin);
        let Some(remote) = remote.filter(|_| admin) else {
            self.update = None;
            self.updating_to = None;
            self.restarting_to = None;
            return;
        };
        let busy = self.restarting_to.is_some()
            || self.update.as_ref().is_some_and(|u| {
                matches!(
                    u.state.as_str(),
                    "checking" | "downloading" | "installed" | "restarting"
                )
            });
        let every = std::time::Duration::from_secs(if busy { 2 } else { 60 });
        if self.update_read.is_some_and(|at| at.elapsed() < every) {
            return;
        }
        self.update_read = Some(std::time::Instant::now());
        self.spawn(move || Done::Update(remote.0.server_update().map_err(|e| e.to_string())));
    }

    /// Has the server look for an update, or install the one available; where it cannot
    /// install itself, its page opens here instead.
    pub fn check_update(&mut self, remote: Option<Arc<Remote<Http>>>) {
        let Some(remote) = remote else {
            return;
        };
        self.updating_to = None;
        self.restarting_to = None;
        if let Some(update) = &mut self.update {
            update.state = "checking".into();
            update.error.clear();
        }
        self.update_read = None;
        self.spawn(move || {
            let asked = remote.0.check_server_update();
            Done::Update(
                asked
                    .and_then(|()| remote.0.server_update())
                    .map_err(|e| e.to_string()),
            )
        });
    }

    pub fn set_update_channel(
        &mut self,
        remote: Option<Arc<Remote<Http>>>,
        channel: freya_protocol::UpdateChannel,
    ) {
        let Some(remote) = remote else {
            return;
        };
        self.updating_to = None;
        self.restarting_to = None;
        if let Some(update) = &mut self.update {
            update.channel = channel;
            update.state = "checking".into();
            update.error.clear();
        }
        self.update_read = None;
        self.spawn(move || {
            let asked = remote.0.set_server_update_channel(channel);
            Done::Update(
                asked
                    .and_then(|()| remote.0.server_update())
                    .map_err(|e| e.to_string()),
            )
        });
    }

    pub fn install_update(&mut self, remote: Option<Arc<Remote<Http>>>) {
        let Some(update) = &self.update else {
            return;
        };
        if !update.can_install {
            // The release's page, where Freya's releases are: a server names no other.
            let releases = format!("https://github.com/{}/", freya_update::REPOSITORY);
            if update.page.starts_with(&releases) {
                crate::update::open_page(&update.page);
            } else {
                log::warn!("the server named a page that is not a release of Freya's");
            }
            return;
        }
        let Some(remote) = remote else {
            return;
        };
        if let Some(update) = &mut self.update {
            if !update.version.is_empty() {
                self.updating_to = Some(update.version.clone());
            }
            update.state = "downloading".into();
            update.progress = 0.0;
            update.error.clear();
        }
        self.update_read = None;
        self.spawn(move || {
            let asked = remote.0.install_server_update();
            Done::Update(
                asked
                    .and_then(|()| remote.0.server_update())
                    .map_err(|e| e.to_string()),
            )
        });
    }

    /// Invites a user named `name`, an admin or a listener, showing the code they join with.
    pub fn invite_user(&mut self, remote: Option<Arc<Remote<Http>>>, name: &str, admin: bool) {
        let Some(remote) = remote else {
            return;
        };
        let (name, role) = (
            name.trim().to_owned(),
            if admin { Role::Admin } else { Role::Listener },
        );
        self.invite = None;
        self.invite_error.clear();
        self.spawn(move || {
            let invited = remote.0.invite_user(&name, role);
            Done::Invited(
                invited
                    .map(|(code, lasts)| (name, code, SystemTime::now() + lasts))
                    .map_err(|e| e.to_string()),
            )
        });
    }

    /// Invites the user `name` again, with a new code.
    pub fn invite_again(&mut self, remote: Option<Arc<Remote<Http>>>, name: &str) {
        let Some(remote) = remote else {
            return;
        };
        let name = name.to_owned();
        self.invite = None;
        self.invite_error.clear();
        self.spawn(move || {
            let invited = remote.0.invite_again(&name);
            Done::Invited(
                invited
                    .map(|(code, lasts)| (name, code, SystemTime::now() + lasts))
                    .map_err(|e| e.to_string()),
            )
        });
    }

    /// Takes the user `name` away, with their devices.
    pub fn remove_user(&mut self, remote: Option<Arc<Remote<Http>>>, name: &str) {
        let Some(remote) = remote else {
            return;
        };
        let name = name.to_owned();
        self.invite_error.clear();
        if self
            .invite
            .as_ref()
            .is_some_and(|(invited, ..)| *invited == name)
        {
            self.invite = None;
        }
        self.spawn(move || Done::Removed(remote.0.remove_user(&name).map_err(|e| e.to_string())));
    }

    /// Stops showing the code a user was invited with.
    pub fn hide_invite_code(&mut self) {
        self.invite = None;
    }

    /// Reads the account and the server's own information again.
    pub fn refresh(&mut self, remote: Option<&Remote<Http>>) {
        let account = remote.and_then(|remote| remote.0.account().ok().flatten());
        let info = remote.and_then(|remote| remote.0.info().ok());
        self.connected(remote, account, info);
    }

    /// The server connected to through `remote`, its account and itself as they say.
    pub fn connected(
        &mut self,
        remote: Option<&Remote<Http>>,
        account: Option<freya_protocol::AccountInfo>,
        info: Option<freya_protocol::ServerFound>,
    ) {
        let Some(remote) = remote else {
            self.account = None;
            self.info = None;
            return;
        };
        self.account = account;
        self.info = info;
        // The fingerprint shown is the certificate's this computer pinned, not what the server
        // says of itself.
        self.fingerprint = remote
            .0
            .certificate()
            .map(freya_protocol::fingerprint)
            .unwrap_or_default();
    }

    /// Opens the page the account's password is set or changed on in the browser.
    pub fn change_password(&mut self, remote: Option<&Remote<Http>>) {
        let Some(remote) = remote else {
            return;
        };
        self.password_error.clear();
        let ticket = match remote.0.password_ticket() {
            Ok(ticket) => ticket,
            Err(e) => {
                self.password_error = e.to_string();
                return;
            }
        };
        let page = match self.proxy() {
            Ok(proxy) => proxy.show_password(remote.0.pages(), ticket),
            Err(e) => {
                self.password_error = e;
                return;
            }
        };
        crate::update::open_page_privately(&page);
        self.password_waiting = true;
    }

    /// Takes this computer's token on `remote` back.
    pub fn log_out(&mut self, remote: Option<&Remote<Http>>) {
        if let Some(remote) = remote
            && let Err(e) = remote.0.log_out()
        {
            log::warn!("could not take this computer's token back: {e}");
        }
        self.account = None;
        self.info = None;
        self.update = None;
        self.updating_to = None;
        self.restarting_to = None;
    }

    pub fn revoke(&mut self, remote: Option<&Remote<Http>>, device: &str) {
        let Some(remote) = remote else {
            return;
        };
        if let Err(e) = remote.0.revoke(device) {
            log::warn!("could not take the device's token back: {e}");
        }
        self.refresh(Some(remote));
    }

    /// Shows the folders in `folder` on the server, or where to start when none.
    pub fn browse(&mut self, remote: Option<&Remote<Http>>, folder: Option<&Path>) {
        let Some(remote) = remote else {
            return;
        };
        match remote.server_folders(folder) {
            Ok(listing) => self.browse = Some(listing),
            Err(e) => log::warn!("could not list the server's folders: {e}"),
        }
    }

    /// The folder shown, the `index`th in it, or the one it is in.
    /// Whether the account is one of the server's admins.
    pub fn is_admin(&self) -> bool {
        self.account.as_ref().is_some_and(|a| a.role == Role::Admin)
    }

    pub fn browsed(&self) -> Option<PathBuf> {
        self.browse.as_ref()?.folder.clone()
    }

    pub fn browsed_into(&self, index: usize) -> Option<PathBuf> {
        self.browse.as_ref()?.folders.get(index).cloned()
    }

    /// Starts choosing a folder for `purpose`: "music", "backup", "restore", "export" (the
    /// folder an export goes to) or "import" (an export to take in, among the files).
    pub fn browse_for(&mut self, remote: Option<&Remote<Http>>, purpose: &str) {
        self.browse_purpose = match purpose {
            "backup" => "backup",
            "restore" => "restore",
            "export" => "export",
            "import" => "import",
            _ => "music",
        };
        let start = match self.browse_purpose {
            "backup" | "export" => self.backup_folder.clone(),
            "restore" | "import" => self
                .restore_file
                .as_ref()
                .and_then(|f| f.parent().map(Path::to_owned)),
            _ => None,
        };
        self.browse(remote, start.as_deref());
    }

    /// The folder shown, as where a backup goes; or where an export goes, which starts it.
    pub fn choose_folder(&mut self, remote: Option<Arc<Remote<Http>>>) {
        let folder = self.browsed();
        let exporting = self.browse_purpose == "export";
        self.stop_browsing();
        let Some(folder) = folder else {
            return;
        };
        self.backup_folder = Some(folder.clone());
        self.backup_error.clear();
        if exporting && let Some(remote) = remote {
            self.transferring = true;
            self.transfer_detail.clear();
            self.spawn(move || {
                Done::Exported(remote.export_data(&folder).map_err(|e| e.to_string()))
            });
        }
    }

    /// The `index`th file shown: as the backup to restore, or the export to take in, which
    /// starts it.
    pub fn choose_file(&mut self, remote: Option<Arc<Remote<Http>>>, index: usize) {
        let file = self.shown_files().get(index).cloned();
        let importing = self.browse_purpose == "import";
        self.stop_browsing();
        let Some(file) = file else {
            return;
        };
        if !importing {
            self.restore_file = Some(file);
            self.restore_error.clear();
            return;
        }
        let Some(remote) = remote else {
            return;
        };
        self.transferring = true;
        self.transfer_detail.clear();
        self.spawn(move || Done::Imported(remote.import_data(&file).map_err(|e| e.to_string())));
    }

    /// The files of the folder shown that what is chosen for takes: backups to restore,
    /// exports to take in.
    fn shown_files(&self) -> Vec<PathBuf> {
        let wanted = |file: &PathBuf| {
            let export = file.extension().is_some_and(|e| e == "freyaexport");
            if self.browse_purpose == "import" {
                export
            } else {
                !export
            }
        };
        self.browse
            .as_ref()
            .map(|b| b.backups.iter().filter(|f| wanted(f)).cloned().collect())
            .unwrap_or_default()
    }

    /// Asks how large a backup is, on a thread.
    pub fn size_backup(&mut self, remote: Option<Arc<Remote<Http>>>) {
        let Some(remote) = remote else {
            return;
        };
        self.spawn(move || Done::BackupSize(remote.backup_size().map_err(|e| e.to_string())));
    }

    /// Starts a backup into the folder chosen, under `password` when it is not empty.
    pub fn start_backup(&mut self, remote: Option<Arc<Remote<Http>>>, password: &str) {
        let (Some(remote), Some(folder)) = (remote, self.backup_folder.clone()) else {
            self.backup_error = "Choose the folder the backup goes to.".into();
            return;
        };
        self.backup_error.clear();
        let password = (!password.is_empty()).then(|| password.to_owned());
        self.spawn(move || {
            Done::BackupStarted(
                remote
                    .start_backup(&folder, password.as_deref())
                    .map_err(|e| e.to_string()),
            )
        });
    }

    /// Restores the backup chosen, opened with `password` when it is sealed: the server checks
    /// it and starts again.
    pub fn restore(&mut self, remote: Option<Arc<Remote<Http>>>, password: &str) {
        let (Some(remote), Some(file)) = (remote, self.restore_file.clone()) else {
            self.restore_error = "Choose the backup to restore.".into();
            return;
        };
        self.restoring = true;
        self.restore_error.clear();
        let password = (!password.is_empty()).then(|| password.to_owned());
        self.spawn(move || {
            Done::Restored(
                remote
                    .restore_backup(&file, password.as_deref())
                    .map_err(|e| e.to_string()),
            )
        });
    }

    /// The folder the one shown is in; none at a drive's top.
    pub fn browsed_up(&self) -> Option<PathBuf> {
        self.browse.as_ref()?.parent.clone()
    }

    /// The `index`th place to start from.
    pub fn browsed_place(&self, index: usize) -> Option<PathBuf> {
        Some(self.browse.as_ref()?.places.get(index)?.path.clone())
    }

    pub fn stop_browsing(&mut self) {
        self.browse = None;
    }

    /// `Server`'s backup properties, with how the backup running goes as the server told.
    pub fn backup_values(
        &self,
        status: &freya_protocol::BackupStatus,
    ) -> Vec<(&'static str, Value)> {
        let shown = |path: &Option<PathBuf>| {
            string(
                path.as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        };
        let progress = if status.total > 0 {
            status.done as f64 / status.total as f64
        } else {
            0.0
        };
        let detail = match status.state.as_str() {
            "done" => status
                .file
                .as_ref()
                .map(|f| format!("Backed up to {}", f.display()))
                .unwrap_or_default(),
            "failed" => status.error.clone(),
            "cancelled" => "The backup was cancelled.".to_owned(),
            _ => String::new(),
        };
        vec![
            ("browse-purpose", string(self.browse_purpose)),
            ("backup-folder", shown(&self.backup_folder)),
            ("restore-file", shown(&self.restore_file)),
            (
                "restore-sealed",
                Value::Bool(
                    self.restore_file
                        .as_ref()
                        .is_some_and(|f| f.extension().is_some_and(|e| e == "freyabackup")),
                ),
            ),
            (
                "backup-size",
                string(self.backup_size.map(size_text).unwrap_or_default()),
            ),
            ("backup-state", string(&status.state)),
            ("backup-progress", Value::Number(progress)),
            ("backup-detail", string(detail)),
            ("backup-error", string(&self.backup_error)),
            ("restoring", Value::Bool(self.restoring)),
            ("restore-error", string(&self.restore_error)),
            ("transferring", Value::Bool(self.transferring)),
            ("transfer-detail", string(&self.transfer_detail)),
        ]
    }

    /// `Server`'s properties but where the library is and how it goes.
    pub fn values(&mut self) -> Vec<(&'static str, Value)> {
        let account = self.account.as_ref();
        self.device_rows.sync(
            account
                .map(|a| a.devices.iter().map(device_row).collect())
                .unwrap_or_default(),
        );
        self.found_rows
            .sync(self.found.iter().map(found_row).collect());
        self.user_rows
            .sync(self.users.iter().map(user_row).collect());
        // Shown only while it lasts.
        if self
            .invite
            .as_ref()
            .is_some_and(|(.., until)| *until <= SystemTime::now())
        {
            self.invite = None;
        }
        let invite = self.invite.as_ref();
        let browse = self.browse.as_ref();
        self.browse_rows.sync(
            browse
                .map(|b| {
                    b.folders
                        .iter()
                        .map(|f| {
                            // Names; a whole path where there is none, as a drive's.
                            let shown = f.file_name().map(|n| n.to_string_lossy().into_owned());
                            string(shown.unwrap_or_else(|| f.to_string_lossy().into_owned()))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        );
        self.browse_backups.sync(
            browse
                .map(|_| {
                    self.shown_files()
                        .iter()
                        .map(|f| {
                            string(
                                f.file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        );
        self.browse_places.sync(
            browse
                .map(|b| {
                    // The innermost place the folder shown is in.
                    let chosen = b.folder.as_ref().and_then(|folder| {
                        b.places
                            .iter()
                            .enumerate()
                            .filter(|(_, place)| folder.starts_with(&place.path))
                            .max_by_key(|(_, place)| place.path.components().count())
                            .map(|(i, _)| i)
                    });
                    b.places
                        .iter()
                        .enumerate()
                        .map(|(i, place)| {
                            Value::Struct(Struct::from_iter([
                                ("name".to_owned(), string(&place.name)),
                                ("kind".to_owned(), string(&place.kind)),
                                ("chosen".to_owned(), Value::Bool(chosen == Some(i))),
                            ]))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        );
        let info = self.info.as_ref();
        // Shown only while it lasts.
        if self
            .connection_code
            .as_ref()
            .is_some_and(|(_, until)| *until <= SystemTime::now())
        {
            self.connection_code = None;
        }
        let code = self.connection_code.clone();
        let code_until = code
            .as_ref()
            .and_then(|(_, until)| jiff::Timestamp::try_from(*until).ok())
            .map(|at| {
                at.to_zoned(jiff::tz::TimeZone::system())
                    .strftime("%H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        vec![
            ("browsing", Value::Bool(browse.is_some())),
            (
                "browse-error",
                string(browse.and_then(|b| b.error.clone()).unwrap_or_default()),
            ),
            (
                "browse-has-parent",
                Value::Bool(browse.is_some_and(|b| b.parent.is_some())),
            ),
            (
                "browse-folder",
                string(
                    browse
                        .and_then(|b| b.folder.as_ref())
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ),
            ),
            ("fingerprint", string(&self.fingerprint)),
            (
                "server-name",
                string(info.map(|i| i.name.clone()).unwrap_or_default()),
            ),
            (
                "user",
                string(account.map(|a| a.user.clone()).unwrap_or_default()),
            ),
            (
                "user-initial",
                string(account.map(|a| initial(&a.user)).unwrap_or_default()),
            ),
            (
                "has-password",
                Value::Bool(account.is_some_and(|a| a.has_password)),
            ),
            ("password-error", string(&self.password_error)),
            ("password-waiting", Value::Bool(self.password_waiting)),
            ("finding", Value::Bool(self.finding)),
            ("logging-in", Value::Bool(self.login.is_some())),
            (
                "login-address",
                string(
                    self.login
                        .as_ref()
                        .map(|l| l.pin.address.to_string())
                        .unwrap_or_default(),
                ),
            ),
            (
                "login-name",
                string(
                    self.login
                        .as_ref()
                        .map(|l| l.name.clone())
                        .unwrap_or_default(),
                ),
            ),
            ("login-fingerprint", string(&self.login_fingerprint)),
            ("login-busy", Value::Bool(self.login_busy)),
            ("login-waiting", Value::Bool(self.login_waiting)),
            ("login-verified", Value::Bool(self.login_verified)),
            (
                "connection-code",
                string(
                    code.as_ref()
                        .map(|(code, _)| code.clone())
                        .unwrap_or_default(),
                ),
            ),
            ("connection-code-until", string(code_until)),
            ("connection-code-error", string(&self.connection_code_error)),
            ("login-error", string(&self.login_error)),
            (
                "login-kind",
                string(match &self.claim {
                    None => "log-in",
                    Some((_, Claim::Adopt)) => "adopt",
                    Some((_, Claim::Join { .. })) => "join",
                }),
            ),
            (
                "login-user",
                string(match &self.claim {
                    Some((_, Claim::Join { user })) => user.as_str(),
                    _ => "",
                }),
            ),
            (
                "admin",
                Value::Bool(account.is_some_and(|a| a.role == Role::Admin)),
            ),
            ("owner", Value::Bool(account.is_some_and(|a| a.owner))),
            (
                "update-state",
                string(self.update.as_ref().map_or("", |u| u.state.as_str())),
            ),
            (
                "update-version",
                string(self.update.as_ref().map_or("", |u| u.version.as_str())),
            ),
            (
                "update-current",
                string(self.update.as_ref().map_or("", |u| u.current.as_str())),
            ),
            (
                "update-notes",
                string(self.update.as_ref().map_or("", |u| u.notes.as_str())),
            ),
            (
                "update-progress",
                Value::Number(self.update.as_ref().map_or(0.0, |u| f64::from(u.progress))),
            ),
            (
                "update-error",
                string(self.update.as_ref().map_or("", |u| u.error.as_str())),
            ),
            (
                "update-can-install",
                Value::Bool(self.update.as_ref().is_some_and(|u| u.can_install)),
            ),
            (
                "update-channel",
                string(
                    self.update
                        .as_ref()
                        .map_or("stable", |u| u.channel.as_str()),
                ),
            ),
            (
                "invite-code",
                string(
                    invite
                        .map(|(_, code, _)| freya_protocol::show_code(code))
                        .unwrap_or_default(),
                ),
            ),
            (
                "invite-for",
                string(invite.map(|(name, ..)| name.clone()).unwrap_or_default()),
            ),
            (
                "invite-until",
                string(invite.map(|(.., until)| day(*until)).unwrap_or_default()),
            ),
            ("invite-error", string(&self.invite_error)),
        ]
    }
}

/// The day `at` is, here: "2026-10-30".
fn day(at: SystemTime) -> String {
    jiff::Timestamp::try_from(at)
        .map(|at| {
            at.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}

/// A row of `Server.users`.
fn user_row(user: &UserInfo) -> Value {
    let state = if user.owner {
        "owner"
    } else if user.joined {
        "joined"
    } else if user.invited_until.is_some() {
        "invited"
    } else {
        "not-joined"
    };
    Value::Struct(Struct::from_iter([
        ("name".to_owned(), string(&user.name)),
        (
            "role".to_owned(),
            string(match user.role {
                Role::Admin => "admin",
                Role::Listener => "listener",
            }),
        ),
        ("state".to_owned(), string(state)),
        (
            "invited-until".to_owned(),
            string(user.invited_until.map(day).unwrap_or_default()),
        ),
        ("devices".to_owned(), Value::Number(f64::from(user.devices))),
    ]))
}

/// The certificate of the server at `address`, to pin, and its fingerprint.
fn certificate(
    address: Result<SocketAddr, String>,
    name: String,
    claimed: Option<String>,
) -> Result<(Pending, String), String> {
    let address = address?;
    let certificate = freya_client::certificate_of(address)
        .map_err(|e| format!("Could not reach the server at {address}: {e}"))?;
    let fingerprint = freya_protocol::fingerprint(&certificate);
    if claimed.is_some_and(|claimed| claimed != fingerprint) {
        return Err(format!(
            "The computer at {address} gave another certificate than it said when it was found: \
             another computer may be answering in the server's place."
        ));
    }
    let pin = Pin {
        address,
        certificate,
    };
    Ok((Pending { pin, name }, fingerprint))
}

/// Freya Server on this computer, proved by the certificate in its folder, named as the
/// computer is; with what this device may do while it is not adopted, by the code there.
fn this_computer() -> Result<ThisComputer, String> {
    let address: SocketAddr = freya_protocol::LOCAL_ADDRESS
        .parse()
        .map_err(|_| "Freya Server's address on this computer is not one.".to_owned())?;
    let certificate = crate::settings::server_certificate_path()
        .and_then(|file| std::fs::read(file).ok())
        .ok_or("Freya Server on this computer is not this user's: Freya here cannot use it.")?;
    let pin = Pin {
        address,
        certificate,
    };
    // With that certificate: else another program answers in its place.
    Http::pinned(pin.clone())
        .version()
        .map_err(|_| "Freya Server on this computer did not answer as itself.".to_owned())?;
    let fingerprint = freya_protocol::fingerprint(&pin.certificate);
    let claim = match adoption_code() {
        Some(code) => freya_client::verify_server(&pin, &code)?,
        None => None,
    };
    let name = crate::settings::device_name();
    Ok((Pending { pin, name }, fingerprint, claim))
}

/// The code Freya Server on this computer is adopted with, while it is not adopted and the code
/// lasts.
fn adoption_code() -> Option<String> {
    let kept = std::fs::read_to_string(crate::settings::adoption_code_path()?).ok()?;
    let mut lines = kept.lines();
    let code = lines.next()?.trim().to_owned();
    let until: u64 = lines.next()?.trim().parse().ok()?;
    let now = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    (until > now && !code.is_empty()).then_some(code)
}

fn device_row(device: &freya_protocol::DeviceInfo) -> Value {
    let date = |at: std::time::SystemTime| {
        jiff::Timestamp::try_from(at)
            .map(|at| at.to_zoned(jiff::tz::TimeZone::system()).date().to_string())
            .unwrap_or_default()
    };
    let joined = match device.joined {
        Some(freya_protocol::Joined::Paired) => "paired",
        Some(freya_protocol::Joined::LoggedIn) => "logged-in",
        None => "",
    };
    Value::Struct(Struct::from_iter([
        ("id".to_owned(), string(&device.id)),
        ("name".to_owned(), string(&device.name)),
        ("connected".to_owned(), string(date(device.created))),
        (
            "used".to_owned(),
            string(device.used.map(date).unwrap_or_default()),
        ),
        ("joined".to_owned(), string(joined)),
        ("this".to_owned(), Value::Bool(device.this)),
    ]))
}

fn found_row(found: &Found) -> Value {
    Value::Struct(Struct::from_iter([
        ("name".to_owned(), string(&found.server.name)),
        ("address".to_owned(), string(found.address.to_string())),
        ("fingerprint".to_owned(), string(&found.server.fingerprint)),
    ]))
}

/// The first letter of a user's name, as their account's button shows it: "A" for "alex".
fn initial(user: &str) -> String {
    user.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

/// What an import took, in a line, the tracks it found nowhere written to the log.
fn imported_text(summary: &freya_protocol::ImportSummary) -> String {
    for missing in &summary.missing {
        log::info!("not found here, so not taken in: {missing}");
    }
    let mut text = format!(
        "Took in {} plays, {} playlists, {} stations, {} favourites and {} changes.",
        summary.plays, summary.playlists, summary.stations, summary.favorites, summary.edits
    );
    if summary.missing_count > 0 {
        text.push_str(&format!(
            " {} tracks were not found here: Activity's log names them.",
            summary.missing_count
        ));
    }
    if !summary.users_left_out.is_empty() {
        text.push_str(&format!(
            " Left out, as this server has no such user: {}.",
            summary.users_left_out.join(", ")
        ));
    }
    text
}

/// "1.2 GB", "340 MB".
fn size_text(bytes: u64) -> String {
    const MB: f64 = 1_000_000.0;
    let mb = bytes as f64 / MB;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else {
        format!("{} MB", mb.ceil() as u64)
    }
}

#[cfg(test)]
mod initial_tests {
    #[test]
    fn a_users_initial_is_their_first_letter() {
        assert_eq!(super::initial("alex"), "A");
        assert_eq!(super::initial("_émile"), "É");
        assert_eq!(super::initial(""), "");
    }

    #[test]
    fn server_update_survives_restart_disconnect_and_marks_updated() {
        let mut panel = super::ServerPanel::new();
        let make = |state: &str, current: &str, version: &str| freya_protocol::ServerUpdate {
            state: state.into(),
            current: current.into(),
            version: version.into(),
            notes: "New features".into(),
            progress: 1.0,
            error: String::new(),
            can_install: true,
            page: String::new(),
            channel: freya_protocol::UpdateChannel::Stable,
        };

        panel.apply_update_result(Ok(make("available", "0.4.3", "0.4.4")));
        assert_eq!(panel.update.as_ref().unwrap().state, "available");

        // Server installs the update and begins restarting.
        panel.apply_update_result(Ok(make("installed", "0.4.3", "0.4.4")));
        assert_eq!(panel.update.as_ref().unwrap().state, "restarting");
        assert!(panel.restarting_to.is_some());

        // Brief disconnect while the old server exits and the new one boots: stays "restarting".
        panel.apply_update_result(Err("connection refused".into()));
        let status = panel.update.as_ref().expect("kept during restart");
        assert_eq!(status.state, "restarting");
        assert_eq!(status.version, "0.4.4");

        // New server answers on the updated version: transitions to "updated" and requests refresh.
        panel.apply_update_result(Ok(make("idle", "0.4.4", "")));
        let status = panel.update.as_ref().unwrap();
        assert_eq!(status.state, "updated");
        assert_eq!(status.current, "0.4.4");
        assert_eq!(status.version, "0.4.4");
        assert!(panel.restarting_to.is_none());
        assert!(panel.take_refresh_wanted());

        // Subsequent background "idle" poll on the same version preserves "updated".
        panel.apply_update_result(Ok(make("idle", "0.4.4", "")));
        assert_eq!(panel.update.as_ref().unwrap().state, "updated");
    }

    #[test]
    fn fast_server_restart_between_polls_still_marks_updated() {
        let mut panel = super::ServerPanel::new();
        let make = |state: &str, current: &str, version: &str| freya_protocol::ServerUpdate {
            state: state.into(),
            current: current.into(),
            version: version.into(),
            notes: "New features".into(),
            progress: 0.5,
            error: String::new(),
            can_install: true,
            page: String::new(),
            channel: freya_protocol::UpdateChannel::Stable,
        };

        // Update is downloading when the server finishes and restarts before the next poll.
        panel.apply_update_result(Ok(make("downloading", "0.5.0", "0.5.2")));
        assert_eq!(panel.updating_to.as_deref(), Some("0.5.2"));

        // Case 1: next poll directly hits the restarted 0.5.2 server in "idle".
        panel.apply_update_result(Ok(make("idle", "0.5.2", "")));
        let status = panel.update.as_ref().unwrap();
        assert_eq!(status.state, "updated");
        assert_eq!(status.current, "0.5.2");
        assert_eq!(status.version, "0.5.2");
        assert!(panel.take_refresh_wanted());

        // Case 2: disconnect during download/restart before an "installed" poll was ever seen.
        panel.apply_update_result(Ok(make("downloading", "0.5.2", "0.5.3")));
        panel.apply_update_result(Err("connection refused".into()));
        assert_eq!(panel.update.as_ref().unwrap().state, "restarting");
        panel.apply_update_result(Ok(make("idle", "0.5.3", "")));
        assert_eq!(panel.update.as_ref().unwrap().state, "updated");
        assert_eq!(panel.update.as_ref().unwrap().current, "0.5.3");
    }
}
