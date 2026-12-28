//! Updating Freya Server: it looks for a newer release of itself once a day, and installs it
//! only when an admin says so, from Freya's Server tab or the server's own menu. Installed, the
//! server stops and starts again as the new version.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use freya_protocol::{ServerUpdate, UpdateChannel as ProtocolChannel};
use freya_update::{Product, State, UpdateChannel, Updater};

/// How long after starting the server first looks: not while it opens the library.
const FIRST_CHECK: Duration = Duration::from_secs(60);
/// How often the thread takes in what the updater found: quicker while checking or downloading
/// so the menu reflects progress promptly.
const POLL_IDLE: Duration = Duration::from_secs(1);
const POLL_BUSY: Duration = Duration::from_millis(250);

/// The exit code that has launchd or systemd start the server again, as the new version: they
/// start it again only when it fails.
pub const RESTART_EXIT_CODE: i32 = 75;

/// What the server ends with: 0, or [`RESTART_EXIT_CODE`] after an update.
pub static EXIT_CODE: AtomicI32 = AtomicI32::new(0);

fn to_update_channel(channel: ProtocolChannel) -> UpdateChannel {
    match channel {
        ProtocolChannel::Stable => UpdateChannel::Stable,
        ProtocolChannel::Nightly => UpdateChannel::Nightly,
    }
}

fn to_protocol_channel(channel: UpdateChannel) -> ProtocolChannel {
    match channel {
        UpdateChannel::Stable => ProtocolChannel::Stable,
        UpdateChannel::Nightly => ProtocolChannel::Nightly,
    }
}

type ChangeCallback = Box<dyn Fn() + Send + Sync>;

/// The server's updater, shared by the API, the menu and its own thread.
pub struct Updates {
    updater: Mutex<Updater>,
    on_channel: Option<Box<dyn Fn(ProtocolChannel) + Send + Sync>>,
    revision: AtomicU64,
    on_change: Mutex<Option<ChangeCallback>>,
}

impl Updates {
    /// Starts looking for updates on `channel`; `stop` stops the server once one is installed,
    /// and `on_channel` persists channel changes made by an admin.
    pub fn start(
        stop: Sender<()>,
        channel: ProtocolChannel,
        on_channel: impl Fn(ProtocolChannel) + Send + Sync + 'static,
    ) -> Arc<Self> {
        let mut updater = Updater::new(Product::Server, env!("CARGO_PKG_VERSION"));
        updater.set_channel(to_update_channel(channel));
        let updates = Arc::new(Self {
            updater: Mutex::new(updater),
            on_channel: Some(Box::new(on_channel)),
            revision: AtomicU64::new(0),
            on_change: Mutex::new(None),
        });
        let follower = Arc::clone(&updates);
        let _ = std::thread::Builder::new()
            .name("freya-updates".into())
            .spawn(move || follower.follow(&stop));
        updates
    }

    fn updater(&self) -> std::sync::MutexGuard<'_, Updater> {
        self.updater.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Monotonic counter incremented whenever the updater's state or channel changes.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Registers a callback invoked whenever the updater's state changes (for waking a UI loop).
    pub fn set_on_change(&self, cb: impl Fn() + Send + Sync + 'static) {
        *self.on_change.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(cb));
    }

    fn notify_changed(&self) {
        self.revision.fetch_add(1, Ordering::Release);
        if let Some(cb) = self
            .on_change
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            cb();
        }
    }

    /// Looks once a day, takes in what was found, and restarts once an update is installed.
    fn follow(&self, stop: &Sender<()>) {
        let mut next = Instant::now() + FIRST_CHECK;
        let mut busy = false;
        loop {
            std::thread::sleep(if busy { POLL_BUSY } else { POLL_IDLE });
            let (changed, should_restart) = {
                let mut updater = self.updater();
                let mut changed = updater.poll();
                if Instant::now() >= next {
                    next = Instant::now() + freya_update::CHECK_INTERVAL;
                    if matches!(
                        updater.state(),
                        State::Idle | State::UpToDate | State::Failed(_)
                    ) {
                        updater.check(false, None);
                        changed = true;
                    }
                }
                busy = matches!(
                    updater.state(),
                    State::Checking { .. } | State::Downloading { .. }
                );
                let restart = if let State::Installed(release) = updater.state() {
                    log::info!(
                        "Freya Server {} is installed; restarting",
                        release.display_version()
                    );
                    // Under launchd or systemd, they start it again; otherwise it starts the new
                    // one itself, once this one has ended.
                    if supervised() || updater.restart() {
                        if supervised() {
                            EXIT_CODE.store(RESTART_EXIT_CODE, Ordering::Relaxed);
                        }
                        true
                    } else {
                        changed = true;
                        false
                    }
                } else {
                    false
                };
                (changed, restart)
            };
            if changed {
                self.notify_changed();
            }
            if should_restart {
                let _ = stop.send(());
                return;
            }
        }
    }

    /// Current update status, as shown in the menu and over the admin API.
    pub fn snapshot(&self) -> ServerUpdate {
        crate::serve::Updating::status(self)
    }

    /// Checks for updates immediately (user-initiated).
    pub fn check_now(&self) {
        crate::serve::Updating::check(self);
    }

    /// Switches update channel, persists it, and checks for updates on the new channel.
    pub fn set_channel_now(&self, channel: ProtocolChannel) {
        crate::serve::Updating::set_channel(self, channel);
    }

    /// Installs the available update; the release's page where the server cannot install
    /// itself, for the menu to open.
    pub fn install_or_page(&self) -> Option<String> {
        let page = self.updater().install();
        self.notify_changed();
        page
    }
}

impl crate::serve::Updating for Updates {
    fn status(&self) -> ServerUpdate {
        let updater = self.updater();
        let (state, release, progress, error) = match updater.state() {
            State::Idle => ("idle", None, 0.0, ""),
            State::Checking { asked } => (if *asked { "checking" } else { "idle" }, None, 0.0, ""),
            State::UpToDate => ("up-to-date", None, 0.0, ""),
            State::Available(release) => ("available", Some(release), 0.0, ""),
            State::Downloading { release, progress } => {
                ("downloading", Some(release), *progress, "")
            }
            State::Installed(release) => ("installed", Some(release), 1.0, ""),
            State::Failed(error) => ("failed", None, 0.0, error.as_str()),
        };
        ServerUpdate {
            state: state.into(),
            current: updater.current_display(),
            version: release
                .map(freya_update::Release::display_version)
                .unwrap_or_default(),
            notes: release
                .and_then(|r| r.body.as_deref())
                .map(freya_update::plain_notes)
                .unwrap_or_default(),
            progress,
            error: error.into(),
            can_install: updater.can_install(),
            page: release.map(|r| r.html_url.clone()).unwrap_or_default(),
            channel: to_protocol_channel(updater.channel()),
        }
    }

    fn check(&self) {
        self.updater().check(true, None);
        self.notify_changed();
    }

    fn install(&self) {
        // Where the server cannot install itself, the admin is shown the page instead.
        let _ = self.updater().install();
        self.notify_changed();
    }

    fn set_channel(&self, channel: ProtocolChannel) {
        {
            let mut updater = self.updater();
            updater.set_channel(to_update_channel(channel));
            updater.check(true, None);
        }
        self.notify_changed();
        if let Some(on_channel) = &self.on_channel {
            on_channel(channel);
        }
    }
}

/// Whether launchd or systemd started the server, as what starts it at login, and starts it
/// again when it fails.
fn supervised() -> bool {
    #[cfg(target_os = "macos")]
    let launchd =
        std::env::var_os("XPC_SERVICE_NAME").is_some_and(|name| name == crate::autostart::LABEL);
    #[cfg(not(target_os = "macos"))]
    let launchd = false;
    launchd || std::env::var_os("INVOCATION_ID").is_some()
}

/// Whether the server is to start again once it has stopped: a backup is to be restored.
pub static START_AGAIN: AtomicBool = AtomicBool::new(false);

/// Once the server has stopped: when it is to start again, under launchd or systemd by
/// ending with [`RESTART_EXIT_CODE`], otherwise by starting itself, told to wait for this one
/// to end (`--after`).
pub fn after_stop() {
    if !START_AGAIN.load(Ordering::Relaxed) {
        return;
    }
    if supervised() {
        EXIT_CODE.store(RESTART_EXIT_CODE, Ordering::Relaxed);
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        log::warn!("could not start again: the server's program is unknown");
        return;
    };
    // As it was started, but for an earlier `--after`.
    let mut args = Vec::new();
    let mut given = std::env::args().skip(1);
    while let Some(arg) = given.next() {
        if arg == "--after" {
            given.next();
        } else {
            args.push(arg);
        }
    }
    let started = std::process::Command::new(program)
        .args(args)
        .arg("--after")
        .arg(std::process::id().to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = started {
        log::warn!("could not start again: {e}");
    }
}

/// Waits, at most a minute, for the server that started this one (`--after`) to end.
pub fn wait_for(process: u32) {
    let until = Instant::now() + Duration::from_secs(60);
    while running(process) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(unix)]
#[allow(unsafe_code, reason = "asks the system whether a process runs")]
fn running(process: u32) -> bool {
    let Ok(process) = libc::pid_t::try_from(process) else {
        return false;
    };
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(process, 0) == 0 }
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "asks the system whether a process runs")]
fn running(process: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: a handle opened here, waited on briefly, and closed.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
        if handle.is_null() {
            return false;
        }
        let waited = WaitForSingleObject(handle, 0);
        CloseHandle(handle);
        waited == WAIT_TIMEOUT
    }
}

#[cfg(not(any(unix, windows)))]
fn running(_process: u32) -> bool {
    false
}
