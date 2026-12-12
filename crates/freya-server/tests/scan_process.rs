//! Scans in a process of their own, by the server's own program as cargo built it: that one
//! fills the library, that it ends when told to and when nobody holds its input any more,
//! and that one ended from outside is a scan that failed.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use freya_library::Library;
use freya_library::library::ScanOptions;
use freya_media::pictures::Pictures;
use freya_protocol::{ScanEvent, ServerEvents, ServerSettings, ServiceEvent};
use freya_server::scans::{ARGUMENT, Scans};
use freya_server::{Service, ServiceConfig};

/// The server's program.
fn program() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_freya-server"))
}

/// A folder of this test's own, with `tracks` tracks in its `music`.
fn folder(name: &str, tracks: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("freya-scans-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("music")).unwrap();
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../freya-decode/tests/fixtures/sine.flac");
    // The same file under many names: as many tracks to a scan, and made at once. A file has
    // 1,024 names at most on NTFS, so every 500th is a copy, which the next ones name.
    let mut copy = PathBuf::new();
    for track in 0..tracks {
        let file = dir.join(format!("music/{track}.flac"));
        if track % 500 == 0 {
            std::fs::copy(&fixture, &file).unwrap();
            copy = file;
        } else {
            std::fs::hard_link(&copy, &file).unwrap();
        }
    }
    dir
}

/// Enough tracks that a scan of them takes far longer than stopping or ending its process
/// does, however fast the computer.
const MANY: usize = 4000;

/// The events of `scans` until `wanted` says so of one, which is returned.
fn wait_for(scans: &mut Scans, wanted: impl Fn(&ScanEvent) -> bool) -> ScanEvent {
    let started = Instant::now();
    loop {
        for event in scans.poll() {
            if wanted(&event) {
                return event;
            }
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no such event");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Whether the process `id` is still there.
#[cfg(unix)]
fn lives(id: u32) -> bool {
    Command::new("kill")
        .args(["-0", &id.to_string()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// What a scan's process is told to scan `dir`, as this version of the program.
fn told(dir: &Path, version: &str) -> String {
    serde_json::json!({
        "version": version,
        "database": { "Text": dir.join("library.db") },
        "pictures": null,
        "asked": {
            "deezer": false,
            "fanart_key": null,
            "lastfm": false,
            "wikipedia": false,
            "album_kinds": false,
        },
        "work": { "Scan": {
            "folders": [{ "Text": dir.join("music") }],
            "rescan": false,
            "only": [],
        } },
    })
    .to_string()
}

#[test]
fn a_scan_in_a_process_of_its_own_fills_the_library() {
    let dir = folder("fills", 3);
    let mut scans = Scans::new(Some(program()));
    let options = ScanOptions {
        pictures: Some(Pictures::new(dir.join("pictures"))),
        ..ScanOptions::default()
    };
    scans.start(dir.join("library.db"), vec![dir.join("music")], options);
    let process = scans.process().expect("a process of its own");
    assert_ne!(process, std::process::id());
    let finished = wait_for(&mut scans, |e| matches!(e, ScanEvent::Finished(_)));
    assert!(matches!(finished, ScanEvent::Finished(summary) if summary.added == 3));
    let started = Instant::now();
    while scans.is_running() || scans.process().is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "it never ended"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let library = Library::open(&dir.join("library.db")).unwrap();
    assert_eq!(library.all_tracks().unwrap().len(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_service_given_the_program_scans_in_a_process_of_its_own() {
    let dir = folder("service", 2);
    let config = ServiceConfig {
        settings: ServerSettings {
            library_folders: vec![dir.join("music")],
            watch_folders: false,
            ..ServerSettings::default()
        },
        scans_allowed: true,
        scan_program: Some(program()),
        ..ServiceConfig::default()
    };
    let service = Service::start(dir.join("library.db"), None, config).unwrap();
    let events = service.events().unwrap();
    let mut seen = Vec::new();
    loop {
        let event = events
            .recv_timeout(Duration::from_secs(60))
            .unwrap_or_else(|_| panic!("the scan did not end: {seen:?}"));
        let ended = event == ServiceEvent::ScanEnded;
        seen.push(event);
        if ended {
            break;
        }
    }
    assert!(
        seen.iter()
            .any(|e| matches!(e, ServiceEvent::Scan(ScanEvent::Finished(s)) if s.added == 2)),
        "{seen:?}"
    );
    drop(service);
    let library = Library::open(&dir.join("library.db")).unwrap();
    assert_eq!(library.all_tracks().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_scan_told_to_stop_ends_its_process_and_keeps_what_it_wrote() {
    let dir = folder("stops", MANY);
    let mut scans = Scans::new(Some(program()));
    scans.start(
        dir.join("library.db"),
        vec![dir.join("music")],
        ScanOptions::default(),
    );
    let process = scans.process().unwrap();
    wait_for(&mut scans, |_| true);
    let asked = Instant::now();
    scans.stop();
    assert!(
        asked.elapsed() < Duration::from_secs(20),
        "it was not ended"
    );
    assert!(scans.process().is_none() && !scans.is_running());
    assert!(scans.poll().is_empty(), "a stopped scan says no more");
    #[cfg(unix)]
    assert!(!lives(process), "its process is gone");
    #[cfg(not(unix))]
    let _ = process;
    // Stopped part of the way or not: the library opens, with what was written.
    let library = Library::open(&dir.join("library.db")).unwrap();
    assert!(library.all_tracks().unwrap().len() <= MANY);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[cfg(unix)]
fn a_scan_whose_process_is_ended_has_failed() {
    let dir = folder("ended", MANY);
    let mut scans = Scans::new(Some(program()));
    scans.start(
        dir.join("library.db"),
        vec![dir.join("music")],
        ScanOptions::default(),
    );
    // At once: it has not read its first file yet.
    let process = scans.process().unwrap();
    let ended = Command::new("kill")
        .args(["-9", &process.to_string()])
        .status()
        .unwrap();
    assert!(ended.success());
    let failed = wait_for(&mut scans, |e| {
        matches!(e, ScanEvent::Finished(_) | ScanEvent::Failed(_))
    });
    assert!(
        matches!(&failed, ScanEvent::Failed(why) if why.contains("ended before")),
        "{failed:?}"
    );
    let started = Instant::now();
    while scans.is_running() || scans.process().is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "it never ended"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    // And the next one runs as if nothing had happened.
    scans.start(
        dir.join("library.db"),
        vec![dir.join("music")],
        ScanOptions::default(),
    );
    let finished = wait_for(&mut scans, |e| {
        matches!(e, ScanEvent::Finished(_) | ScanEvent::Failed(_))
    });
    assert!(matches!(finished, ScanEvent::Finished(_)), "{finished:?}");
    let library = Library::open(&dir.join("library.db")).unwrap();
    assert_eq!(library.all_tracks().unwrap().len(), MANY);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_scan_ends_when_nobody_holds_its_input() {
    let dir = folder("orphan", MANY);
    let mut child = Command::new(program())
        .arg(ARGUMENT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", told(&dir, env!("CARGO_PKG_VERSION"))).unwrap();
    // As when its server ends: the system closes what the server held. At once, before the
    // scan has read its first file.
    drop(input);
    let output = BufReader::new(child.stdout.take().unwrap());
    let closed = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(closed.elapsed() < Duration::from_secs(20), "it scans on");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(status.success());
    // What it said before it ended is events, and none that the scan finished.
    let said: Vec<ScanEvent> = output
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).expect("an event a line"))
        .collect();
    assert!(
        !said.iter().any(|e| matches!(e, ScanEvent::Finished(_))),
        "it stopped part of the way: {said:?}"
    );
    let library = Library::open(&dir.join("library.db")).unwrap();
    assert!(library.all_tracks().unwrap().len() < MANY);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_program_of_another_version_does_not_touch_the_library() {
    let dir = folder("version", 1);
    let mut child = Command::new(program())
        .arg(ARGUMENT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", told(&dir, "0.0.1")).unwrap();
    let output = child.wait_with_output().unwrap();
    drop(input);
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8(output.stdout).unwrap();
    let events: Vec<ScanEvent> = said
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(
        matches!(&events[..], [ScanEvent::Failed(why)] if why.contains("0.0.1")),
        "{events:?}"
    );
    assert!(!dir.join("library.db").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_scan_told_nothing_it_understands_says_so_and_ends() {
    let mut child = Command::new(program())
        .arg(ARGUMENT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "scan everything, please").unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8(output.stdout).unwrap();
    let event: ScanEvent = serde_json::from_str(said.trim()).unwrap();
    assert!(matches!(event, ScanEvent::Failed(_)), "{event:?}");
}
