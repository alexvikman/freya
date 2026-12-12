//! Scans in a process of their own.
//!
//! A scan reads every file's tags and decodes a picture for every album, on several threads,
//! and what it held the allocator keeps long after: a server that had scanned a thousand
//! albums held 179 MB where it holds 14 MB at rest, and 80 MB still five minutes on. So the
//! server starts its own program again for each scan, with [`ARGUMENT`], and the system has
//! all of a scan's memory back when it ends. A file that brings a decoder down takes the scan
//! with it, and not the server.
//!
//! The scan is told what to do on its input, a line of JSON, since what it is told holds the
//! user's keys, which an argument would show to every program on the computer. What happens
//! comes on its output, a [`ScanEvent`] a line; what it logs comes on its errors' stream, an
//! entry a line, and goes into the server's log. Its input closed stops it, and the system
//! closes it if the server ends: no scan outlives its server.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use freya_library::Scanner;
use freya_library::library::{Online, ScanOptions};
use freya_media::pictures::Pictures;
use freya_protocol::ScanEvent;
use serde::{Deserialize, Serialize};

/// What the server's program is started with to run a scan: the server's own, and no user's.
pub const ARGUMENT: &str = "--scan";

/// How long a scan told to stop may take to end before it is ended: longer than what it asks
/// of the internet waits for an answer. What it wrote is whole either way: the library is
/// written in transactions, and a picture is written under another name first.
const PATIENCE: Duration = Duration::from_secs(30);

/// How often the scan's process looks for what its scan has to say, and whether to stop.
const LOOK: Duration = Duration::from_millis(10);

/// Runs scans, one at a time: in a process of their own when given the server's program, and
/// on a thread here without, as tests of other things do.
pub enum Scans {
    Here(Scanner),
    Apart(Apart),
}

impl Scans {
    pub fn new(program: Option<PathBuf>) -> Self {
        match program {
            Some(program) => Self::Apart(Apart::new(program)),
            None => Self::Here(Scanner::new()),
        }
    }

    /// Scans `folders` into the library at `database` as `options` say, stopping a scan that
    /// is still running first.
    pub fn start(&mut self, database: PathBuf, folders: Vec<PathBuf>, options: ScanOptions) {
        match self {
            Self::Here(scanner) => scanner.start(database, folders, options),
            Self::Apart(apart) => apart.run(Job {
                version: VERSION.to_owned(),
                database: (&database).into(),
                pictures: options.pictures.as_ref().map(|p| p.dir().into()),
                asked: (&options.online).into(),
                work: Work::Scan {
                    folders: folders.iter().map(Into::into).collect(),
                    rescan: options.rescan,
                    only: options.only.iter().map(Into::into).collect(),
                },
            }),
        }
    }

    /// Asks the internet what `artists` lack, as `online` allows, without scanning. Stops a
    /// scan that is still running first.
    pub fn fetch(
        &mut self,
        database: PathBuf,
        artists: Option<Vec<String>>,
        online: Online,
        pictures: Pictures,
    ) {
        match self {
            Self::Here(scanner) => scanner.fetch(database, artists, online, pictures),
            Self::Apart(apart) => apart.run(Job {
                version: VERSION.to_owned(),
                database: (&database).into(),
                pictures: Some(pictures.dir().into()),
                asked: (&online).into(),
                work: Work::Fetch { artists },
            }),
        }
    }

    /// Makes every album's color again from its cover, without scanning. Stops a scan that
    /// is still running first.
    pub fn make_colors(&mut self, database: PathBuf, pictures: Pictures) {
        match self {
            Self::Here(scanner) => scanner.make_colors(database, pictures),
            Self::Apart(apart) => apart.run(Job {
                version: VERSION.to_owned(),
                database: (&database).into(),
                pictures: Some(pictures.dir().into()),
                asked: Asked::default(),
                work: Work::Colors,
            }),
        }
    }

    /// Stops a running scan and waits for it; what it wrote so far is kept.
    pub fn stop(&mut self) {
        match self {
            Self::Here(scanner) => scanner.stop(),
            Self::Apart(apart) => apart.stop(),
        }
    }

    /// Whether a scan still has something to say. One that has not has sent every event.
    pub fn is_running(&mut self) -> bool {
        match self {
            Self::Here(scanner) => scanner.is_running(),
            Self::Apart(apart) => apart.is_running(),
        }
    }

    /// Events that have arrived since the last call.
    pub fn poll(&mut self) -> Vec<ScanEvent> {
        match self {
            Self::Here(scanner) => scanner.poll().collect(),
            Self::Apart(apart) => apart.events.try_iter().collect(),
        }
    }

    /// The process the scan running now runs in, when in one of its own.
    pub fn process(&self) -> Option<u32> {
        match self {
            Self::Here(_) => None,
            Self::Apart(apart) => apart.running.as_ref().map(|running| running.child.id()),
        }
    }
}

/// Scans in processes of their own, one at a time.
pub struct Apart {
    program: PathBuf,
    events_out: Sender<ScanEvent>,
    events: Receiver<ScanEvent>,
    running: Option<Running>,
}

/// A scan's process, and what reads from it.
struct Running {
    child: Child,
    /// Held open for as long as the scan may run: closed, it stops.
    input: Option<ChildStdin>,
    /// The process has said all it had to say.
    ended: Arc<AtomicBool>,
    /// The scan was told to stop: its ending without a word is no failure.
    stopping: Arc<AtomicBool>,
    readers: Vec<JoinHandle<()>>,
}

impl Apart {
    fn new(program: PathBuf) -> Self {
        let (events_out, events) = channel();
        Self {
            program,
            events_out,
            events,
            running: None,
        }
    }

    /// Starts a process for `job`, stopping the one that still runs first. One that cannot be
    /// started is a scan that failed.
    fn run(&mut self, job: Job) {
        self.stop();
        match self.started(&job) {
            Ok(running) => self.running = Some(running),
            Err(e) => {
                log::warn!("scan: could not start its process: {e}");
                let failed = ScanEvent::Failed(format!("could not start the scan: {e}"));
                let _ = self.events_out.send(failed);
            }
        }
    }

    fn started(&self, job: &Job) -> std::io::Result<Running> {
        let told = serde_json::to_string(job).map_err(std::io::Error::other)?;
        let mut command = Command::new(&self.program);
        command
            .arg(ARGUMENT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // No console of its own, where the server has none.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let (Some(mut input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            end(&mut child);
            return Err(std::io::Error::other("its process has no pipes"));
        };
        if let Err(e) = writeln!(input, "{told}").and_then(|()| input.flush()) {
            end(&mut child);
            return Err(e);
        }
        let ended = Arc::new(AtomicBool::new(false));
        let stopping = Arc::new(AtomicBool::new(false));
        let events = self.events_out.clone();
        let (has_ended, is_stopping) = (Arc::clone(&ended), Arc::clone(&stopping));
        let listener = std::thread::Builder::new()
            .name("freya-scan-events".into())
            .spawn(move || {
                let mut said_how_it_ended = false;
                for line in BufReader::new(output).lines() {
                    let Ok(line) = line else {
                        break;
                    };
                    match serde_json::from_str::<ScanEvent>(&line) {
                        Ok(event) => {
                            said_how_it_ended |=
                                matches!(event, ScanEvent::Finished(_) | ScanEvent::Failed(_));
                            let _ = events.send(event);
                        }
                        Err(e) => log::warn!("scan: its process said what is no event: {e}"),
                    }
                }
                // Brought down by a file, or ended by the system or the user.
                if !said_how_it_ended && !is_stopping.load(Ordering::Relaxed) {
                    log::warn!("scan: its process ended before the scan did");
                    let failed = "the scan's process ended before the scan did";
                    let _ = events.send(ScanEvent::Failed(failed.to_owned()));
                }
                // After the last event: who sees it has every event.
                has_ended.store(true, Ordering::Relaxed);
            })?;
        let logger = std::thread::Builder::new()
            .name("freya-scan-log".into())
            .spawn(move || {
                for line in BufReader::new(errors).lines() {
                    let Ok(line) = line else {
                        break;
                    };
                    log_as_written(&line);
                }
            })?;
        Ok(Running {
            child,
            input: Some(input),
            ended,
            stopping,
            readers: vec![listener, logger],
        })
    }

    fn stop(&mut self) {
        let Some(mut running) = self.running.take() else {
            return;
        };
        running.stopping.store(true, Ordering::Relaxed);
        drop(running.input.take());
        let asked = Instant::now();
        loop {
            match running.child.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) if asked.elapsed() >= PATIENCE => {
                    log::warn!("scan: its process did not stop when told to, and was ended");
                    end(&mut running.child);
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        for reader in running.readers {
            let _ = reader.join();
        }
        // Events from the stopped scan would only confuse whoever reads the next one.
        while self.events.try_recv().is_ok() {}
    }

    fn is_running(&mut self) -> bool {
        let Some(running) = &mut self.running else {
            return false;
        };
        if !running.ended.load(Ordering::Relaxed) {
            return true;
        }
        // It has said all it had to: once it has ended too, nothing of it is left.
        if matches!(running.child.try_wait(), Ok(Some(_)) | Err(_))
            && let Some(running) = self.running.take()
        {
            for reader in running.readers {
                let _ = reader.join();
            }
        }
        false
    }
}

impl Drop for Apart {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Ends a process at once, and waits until the system has taken it away.
fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// This program's version: a scan is run by the same program as its server, and not by one
/// an update has put in its place while the server still runs, which would make the library
/// one the server does not know.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What a scan's process is told to do, as written to its input.
#[derive(Serialize, Deserialize)]
struct Job {
    version: String,
    database: RawPath,
    /// Where albums' covers and artists' pictures are kept.
    pictures: Option<RawPath>,
    asked: Asked,
    work: Work,
}

#[derive(Serialize, Deserialize)]
enum Work {
    /// The library's folders looked through: see [`ScanOptions`].
    Scan {
        folders: Vec<RawPath>,
        rescan: bool,
        only: Vec<RawPath>,
    },
    /// The internet asked what these artists lack, or all of them.
    Fetch { artists: Option<Vec<String>> },
    /// Albums' colors made again from their covers.
    Colors,
}

/// Which services may be asked: [`Online`], with Last.fm as whether it may be, since the
/// process makes its own of this build's key.
#[derive(Serialize, Deserialize, Default)]
struct Asked {
    deezer: bool,
    fanart_key: Option<String>,
    lastfm: bool,
    wikipedia: bool,
    album_kinds: bool,
}

impl From<&Online> for Asked {
    fn from(online: &Online) -> Self {
        Self {
            deezer: online.deezer,
            fanart_key: online.fanart_key.clone(),
            lastfm: online.lastfm.is_some(),
            wikipedia: online.wikipedia,
            album_kinds: online.album_kinds,
        }
    }
}

impl From<Asked> for Online {
    fn from(asked: Asked) -> Self {
        Self {
            deezer: asked.deezer,
            fanart_key: asked.fanart_key,
            lastfm: if asked.lastfm { crate::lastfm() } else { None },
            wikipedia: asked.wikipedia,
            album_kinds: asked.album_kinds,
        }
    }
}

/// A path as it is, whatever its names hold: text when it is text, as nearly all are, and
/// otherwise as the system keeps it, which JSON's text cannot hold.
#[derive(Serialize, Deserialize)]
enum RawPath {
    Text(String),
    /// A path of Unix, which is any bytes.
    Bytes(Vec<u8>),
    /// A path of Windows, which is any 16-bit units.
    Wide(Vec<u16>),
}

impl<P: AsRef<Path> + ?Sized> From<&P> for RawPath {
    fn from(path: &P) -> Self {
        let path = path.as_ref();
        if let Some(text) = path.to_str() {
            return Self::Text(text.to_owned());
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Self::Bytes(path.as_os_str().as_bytes().to_vec())
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            Self::Wide(path.as_os_str().encode_wide().collect())
        }
        #[cfg(not(any(unix, windows)))]
        Self::Text(path.to_string_lossy().into_owned())
    }
}

impl From<RawPath> for PathBuf {
    fn from(path: RawPath) -> Self {
        match path {
            RawPath::Text(text) => text.into(),
            #[cfg(unix)]
            RawPath::Bytes(bytes) => {
                use std::os::unix::ffi::OsStringExt;
                std::ffi::OsString::from_vec(bytes).into()
            }
            #[cfg(windows)]
            RawPath::Wide(units) => {
                use std::os::windows::ffi::OsStringExt;
                std::ffi::OsString::from_wide(&units).into()
            }
            // Written by this program on this system, which writes no such path.
            #[cfg(not(unix))]
            RawPath::Bytes(bytes) => String::from_utf8_lossy(&bytes).into_owned().into(),
            #[cfg(not(windows))]
            RawPath::Wide(units) => String::from_utf16_lossy(&units).into(),
        }
    }
}

/// The scan's process: does what its input says, tells what happens on its output, and ends
/// when the scan has, or when its input closes. What it ends with: 0 when the scan ended as
/// it said, 1 when it could not be told what to do.
pub fn run() -> i32 {
    start_log();
    let mut told = String::new();
    let job = match std::io::stdin().lock().read_line(&mut told) {
        Ok(_) => serde_json::from_str::<Job>(&told).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let mut output = std::io::stdout().lock();
    let job = match job {
        Ok(job) if job.version == VERSION => job,
        Ok(job) => {
            let why = format!(
                "the server is version {} and its program now {VERSION}: it scans once it has \
                 started again",
                job.version
            );
            tell(&mut output, &ScanEvent::Failed(why));
            return 1;
        }
        Err(e) => {
            tell(
                &mut output,
                &ScanEvent::Failed(format!("the scan was not told what to do: {e}")),
            );
            return 1;
        }
    };
    // Nothing more is said on the input: its end is the server's word to stop, or the
    // server's own end.
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    let watch = std::thread::Builder::new()
        .name("freya-scan-input".into())
        .spawn(move || {
            let _ = std::io::stdin().lock().read_to_end(&mut Vec::new());
            stopped.store(true, Ordering::Relaxed);
        });
    if let Err(e) = watch {
        tell(
            &mut output,
            &ScanEvent::Failed(format!("the scan could not watch its input: {e}")),
        );
        return 1;
    }

    let database = PathBuf::from(job.database);
    let pictures = job.pictures.map(|dir| Pictures::new(dir.into()));
    let online = Online::from(job.asked);
    let mut scanner = Scanner::new();
    match (job.work, pictures) {
        (
            Work::Scan {
                folders,
                rescan,
                only,
            },
            pictures,
        ) => scanner.start(
            database,
            folders.into_iter().map(Into::into).collect(),
            ScanOptions {
                pictures,
                rescan,
                only: only.into_iter().map(Into::into).collect(),
                online,
            },
        ),
        (Work::Fetch { artists }, Some(pictures)) => {
            scanner.fetch(database, artists, online, pictures);
        }
        (Work::Colors, Some(pictures)) => scanner.make_colors(database, pictures),
        (Work::Fetch { .. } | Work::Colors, None) => {
            let why = "the scan was given nowhere to keep pictures";
            tell(&mut output, &ScanEvent::Failed(why.to_owned()));
            return 1;
        }
    }
    loop {
        // Asked before the events are read: a scan that had ended by then has sent them all.
        let running = scanner.is_running();
        let events: Vec<ScanEvent> = scanner.poll().collect();
        let mut over = !running;
        for event in events {
            over |= matches!(event, ScanEvent::Finished(_) | ScanEvent::Failed(_));
            // Nobody listens: the server is gone.
            if !tell(&mut output, &event) {
                scanner.stop();
                return 0;
            }
        }
        if over {
            return 0;
        }
        if stop.load(Ordering::Relaxed) {
            scanner.stop();
            return 0;
        }
        std::thread::sleep(LOOK);
    }
}

/// Writes `event` as a line of the output. False when nobody reads it any more. An event
/// that cannot be written as JSON, the folder looked through when its name is no text, is
/// left out: it only says how far the scan is.
fn tell(output: &mut impl Write, event: &ScanEvent) -> bool {
    let Ok(line) = serde_json::to_string(event) else {
        return true;
    };
    writeln!(output, "{line}")
        .and_then(|()| output.flush())
        .is_ok()
}

/// Logs to the errors' stream, an entry a line, for the server to write into its log: what
/// is logged decided as the server decides it.
fn start_log() {
    let env = env_logger::Env::default().default_filter_or(crate::LOG_FILTER);
    let mut builder = env_logger::Builder::from_env(env);
    builder.format(|out, record| {
        let message = record.args().to_string();
        writeln!(
            out,
            "{}\t{}\t{}",
            record.level(),
            record.target(),
            on_one_line(&message)
        )
    });
    let _ = builder.try_init();
}

/// `message` on one line: its line breaks and backslashes written with a backslash.
fn on_one_line(message: &str) -> String {
    let mut line = String::with_capacity(message.len());
    for c in message.chars() {
        match c {
            '\\' => line.push_str("\\\\"),
            '\n' => line.push_str("\\n"),
            '\r' => line.push_str("\\r"),
            c => line.push(c),
        }
    }
    line
}

/// What [`on_one_line`] was given.
fn of_one_line(line: &str) -> String {
    let mut message = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            message.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => message.push('\n'),
            Some('r') => message.push('\r'),
            Some(other) => message.push(other),
            None => message.push('\\'),
        }
    }
    message
}

/// Logs a line of a scan's process as the entry it wrote: with its level and where it is
/// from. Anything else it wrote, as when it is brought down, is logged as a warning.
fn log_as_written(line: &str) {
    let mut parts = line.splitn(3, '\t');
    let level = parts
        .next()
        .and_then(|level| level.parse::<log::Level>().ok());
    match (level, parts.next(), parts.next()) {
        (Some(level), Some(target), Some(message)) => {
            let message = of_one_line(message);
            log::logger().log(
                &log::Record::builder()
                    .level(level)
                    .target(target)
                    .args(format_args!("{message}"))
                    .build(),
            );
        }
        _ => log::warn!("scan: {line}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_of_several_lines_is_one_line_and_itself_again() {
        for message in [
            "plain",
            "two\nlines",
            "a\\nb is no line break",
            "ends with a backslash\\",
            "\r\n\\\\",
            "",
        ] {
            let line = on_one_line(message);
            assert!(!line.contains('\n') && !line.contains('\r'), "{line:?}");
            assert_eq!(of_one_line(&line), message);
        }
    }

    #[test]
    fn a_path_is_told_as_it_is() {
        let text = Path::new("/music/Björk/Debut");
        let told = serde_json::to_string(&RawPath::from(&text)).unwrap();
        let back: PathBuf = serde_json::from_str::<RawPath>(&told).unwrap().into();
        assert_eq!(back, text);
    }

    #[test]
    #[cfg(unix)]
    fn a_path_that_is_no_text_is_told_as_it_is() {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"/music/caf\xe9/01.flac");
        let path = Path::new(name);
        assert!(path.to_str().is_none());
        let told = serde_json::to_string(&RawPath::from(&path)).unwrap();
        let back: PathBuf = serde_json::from_str::<RawPath>(&told).unwrap().into();
        assert_eq!(back, path);
    }

    #[test]
    fn what_may_be_asked_is_told_without_last_fm_itself() {
        let online = Online {
            deezer: true,
            fanart_key: Some("key".to_owned()),
            lastfm: None,
            wikipedia: true,
            album_kinds: false,
        };
        let asked = Asked::from(&online);
        let told = serde_json::to_string(&asked).unwrap();
        let back = Online::from(serde_json::from_str::<Asked>(&told).unwrap());
        assert!(back.deezer && back.wikipedia && !back.album_kinds);
        assert_eq!(back.fanart_key.as_deref(), Some("key"));
        assert!(back.lastfm.is_none());
    }
}
