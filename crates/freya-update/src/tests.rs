//! The whole update: a release list, checksums and a package served from a local web server,
//! signed with a key made for the test, and installed as an AppImage (one file, the same on
//! every system).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::signature::{Ed25519KeyPair, KeyPair};

use super::*;

/// A local web server for `files` (path → body), until the test ends.
struct Server {
    listener: TcpListener,
}

impl Server {
    fn new() -> Self {
        Self {
            listener: TcpListener::bind("127.0.0.1:0").unwrap(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.listener.local_addr().unwrap())
    }

    fn serve(self, files: Vec<(String, Vec<u8>)>) {
        let files = Arc::new(files);
        std::thread::spawn(move || {
            for stream in self.listener.incoming().flatten() {
                let files = Arc::clone(&files);
                std::thread::spawn(move || respond(&stream, &files));
            }
        });
    }
}

fn respond(stream: &std::net::TcpStream, files: &[(String, Vec<u8>)]) {
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let path = request.split_whitespace().nth(1).unwrap_or("").to_owned();
    // The headers end with an empty line.
    let mut header = String::new();
    while reader.read_line(&mut header).unwrap_or(0) > 2 {
        header.clear();
    }
    let mut stream = stream;
    let _ = match files.iter().find(|(p, _)| *p == path) {
        Some((_, body)) => stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            )
            .and_then(|()| stream.write_all(body)),
        None => stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
    };
}

/// An Ed25519 key made for one test, and its public half as an OpenSSH line.
struct Key {
    pair: Ed25519KeyPair,
    line: &'static str,
}

impl Key {
    fn new() -> Self {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let line = format!("ssh-ed25519 {} test", STANDARD.encode(public_blob(&pair)));
        Self {
            pair,
            line: Box::leak(line.into_boxed_str()),
        }
    }

    /// An armored SSH signature over `message` in `namespace`.
    fn sign_in(&self, message: &[u8], namespace: &str) -> String {
        let hash = ring::digest::digest(&ring::digest::SHA512, message);
        let mut signed = b"SSHSIG".to_vec();
        for part in [namespace.as_bytes(), b"", b"sha512", hash.as_ref()] {
            string(&mut signed, part);
        }
        let mut signature = Vec::new();
        string(&mut signature, b"ssh-ed25519");
        string(&mut signature, self.pair.sign(&signed).as_ref());
        let mut blob = b"SSHSIG".to_vec();
        blob.extend_from_slice(&1u32.to_be_bytes());
        let public = public_blob(&self.pair);
        for part in [
            &public[..],
            namespace.as_bytes(),
            b"",
            b"sha512",
            &signature,
        ] {
            string(&mut blob, part);
        }
        format!(
            "-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n",
            STANDARD.encode(blob)
        )
    }

    /// An armored SSH signature over `message`, as `ssh-keygen -Y sign -n freya-release` makes.
    fn sign(&self, message: &[u8]) -> String {
        self.sign_in(message, signing::NAMESPACE)
    }
}

fn public_blob(pair: &Ed25519KeyPair) -> Vec<u8> {
    let mut blob = Vec::new();
    string(&mut blob, b"ssh-ed25519");
    string(&mut blob, pair.public_key().as_ref());
    blob
}

fn string(out: &mut Vec<u8>, value: &[u8]) {
    out.extend_from_slice(&(value.len() as u32).to_be_bytes());
    out.extend_from_slice(value);
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Serves a release 9.0.0 with `package` as the AppImage, and a SHA256SUMS listing `listed`,
/// signed by `signer`; next to a draft, a pre-release and other tags that must be passed over.
/// Returns the list's URL.
fn release_server(package: &[u8], listed: &[u8], signer: &Key) -> String {
    let file = image_target(Path::new("/x/Freya.AppImage")).asset("9.0.0");
    let sums = format!("{}  {file}\n", sha256_hex(listed));
    let signature = signer.sign(sums.as_bytes());
    let server = Server::new();
    let asset = |name: &str| serde_json::json!({ "name": name, "browser_download_url": server.url(&format!("/files/{name}")) });
    let releases = serde_json::json!([
        { "tag_name": "v10.0.0", "draft": true, "html_url": "https://example.com", "assets": [] },
        { "tag_name": "v11.0.0", "prerelease": true, "html_url": "https://example.com", "assets": [] },
        { "tag_name": "nightly", "html_url": "https://example.com", "assets": [] },
        { "tag_name": "v9.0.0", "body": "## New\n- **Faster**", "html_url": "https://example.com/v9",
          "assets": [asset(&file), asset("SHA256SUMS"), asset("SHA256SUMS.sig")] },
        { "tag_name": "v0.0.1", "html_url": "https://example.com", "assets": [] },
    ]);
    let feed = server.url("/releases");
    server.serve(vec![
        ("/releases".to_owned(), releases.to_string().into_bytes()),
        (format!("/files/{file}"), package.to_vec()),
        ("/files/SHA256SUMS".to_owned(), sums.into_bytes()),
        ("/files/SHA256SUMS.sig".to_owned(), signature.into_bytes()),
    ]);
    feed
}

fn wait(updater: &mut Updater) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while updater.busy() {
        updater.poll();
        assert!(Instant::now() < deadline, "the updater never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn temp_image(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("freya-update-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let image = dir.join("Freya.AppImage");
    std::fs::write(&image, b"old Freya").unwrap();
    image
}

fn image_target(image: &Path) -> Target {
    Target {
        product: Product::Freya,
        place: Place::AppImage(image.to_owned()),
    }
}

fn test_updater(feed: String, key: &Key, image: &Path) -> Updater {
    let keys: &'static [&'static str] = Box::leak(vec![key.line].into_boxed_slice());
    Updater::with(
        Product::Freya,
        env!("CARGO_PKG_VERSION"),
        None,
        feed,
        keys,
        keys,
        Some(image_target(image)),
    )
}

#[test]
fn finds_verifies_and_installs_a_release() {
    let key = Key::new();
    let feed = release_server(b"new Freya", b"new Freya", &key);
    let image = temp_image("good");
    let mut updater = test_updater(feed, &key, &image);

    // Not offered on Freya's own check once skipped; offered when the user asks.
    updater.check(false, Some("9.0.0"));
    wait(&mut updater);
    assert!(matches!(updater.state(), State::Idle));
    updater.check(true, Some("9.0.0"));
    wait(&mut updater);
    let State::Available(release) = updater.state() else {
        panic!("9.0.0 is found, not {:?}", updater.state());
    };
    assert_eq!(release.version(), "9.0.0");
    assert_eq!(
        release::plain_notes(release.body.as_deref().unwrap()),
        "New\n• Faster"
    );

    updater.install();
    wait(&mut updater);
    assert!(
        matches!(updater.state(), State::Installed(_)),
        "{:?}",
        updater.state()
    );
    assert_eq!(std::fs::read(&image).unwrap(), b"new Freya");
}

#[test]
fn refuses_a_changed_package_or_another_key() {
    // The package is not the one SHA256SUMS lists.
    let key = Key::new();
    let feed = release_server(b"evil Freya", b"new Freya", &key);
    let image = temp_image("changed");
    let mut updater = test_updater(feed, &key, &image);
    updater.check(true, None);
    wait(&mut updater);
    updater.install();
    wait(&mut updater);
    let State::Failed(error) = updater.state() else {
        panic!("refused, not {:?}", updater.state());
    };
    assert!(error.contains("not the file that was released"), "{error}");
    assert_eq!(std::fs::read(&image).unwrap(), b"old Freya");

    // SHA256SUMS signed with a key Freya does not know.
    let stranger = Key::new();
    let feed = release_server(b"new Freya", b"new Freya", &stranger);
    let image = temp_image("stranger");
    let mut updater = test_updater(feed, &key, &image);
    updater.check(true, None);
    wait(&mut updater);
    updater.install();
    wait(&mut updater);
    let State::Failed(error) = updater.state() else {
        panic!("refused, not {:?}", updater.state());
    };
    assert!(
        error.contains("not signed by Freya's release key"),
        "{error}"
    );
    assert_eq!(std::fs::read(&image).unwrap(), b"old Freya");
}

#[test]
fn nightly_channel_verifies_with_nightly_key_and_tracks_commit_sha() {
    let release_key = Key::new();
    let nightly_key = Key::new();
    let file = image_target(Path::new("/x/Freya.AppImage")).asset("nightly-abcdef1");
    let pkg = b"nightly Freya";
    let sums = format!("{}  {file}\n", sha256_hex(pkg));
    let sig = nightly_key.sign_in(sums.as_bytes(), signing::NIGHTLY_NAMESPACE);

    let stable_file = image_target(Path::new("/x/Freya.AppImage")).asset("0.5.2");
    let stable_pkg = b"stable Freya";
    let stable_sums = format!("{}  {stable_file}\n", sha256_hex(stable_pkg));
    let stable_sig = release_key.sign(stable_sums.as_bytes());

    let server = Server::new();
    let asset = |prefix: &str, name: &str| {
        serde_json::json!({
            "name": name,
            "browser_download_url": server.url(&format!("/{prefix}/{name}")),
        })
    };
    let releases = serde_json::json!([
        {
            "tag_name": "nightly-20261220-125530-abcdef1",
            "target_commitish": "abcdef1234567890abcdef1234567890abcdef12",
            "published_at": "2026-12-20T12:55:30Z",
            "prerelease": true,
            "html_url": "https://example.com/nightly",
            "assets": [asset("n", &file), asset("n", "SHA256SUMS"), asset("n", "SHA256SUMS.sig")]
        },
        {
            "tag_name": "nightly-20261220-090000-1111111",
            "target_commitish": "1111111234567890abcdef1234567890abcdef12",
            "published_at": "2026-12-20T09:00:00Z",
            "prerelease": true,
            "html_url": "https://example.com/nightly-old",
            "assets": []
        },
        {
            "tag_name": "v0.5.2",
            "published_at": "2026-12-21T12:00:00Z",
            "html_url": "https://example.com/v0.5.2",
            "assets": [asset("s", &stable_file), asset("s", "SHA256SUMS"), asset("s", "SHA256SUMS.sig")]
        }
    ]);
    let feed = server.url("/releases");
    server.serve(vec![
        ("/releases".to_owned(), releases.to_string().into_bytes()),
        (format!("/n/{file}"), pkg.to_vec()),
        ("/n/SHA256SUMS".to_owned(), sums.into_bytes()),
        ("/n/SHA256SUMS.sig".to_owned(), sig.into_bytes()),
        (format!("/s/{stable_file}"), stable_pkg.to_vec()),
        ("/s/SHA256SUMS".to_owned(), stable_sums.into_bytes()),
        ("/s/SHA256SUMS.sig".to_owned(), stable_sig.into_bytes()),
    ]);

    let rel_keys: &'static [&'static str] = Box::leak(vec![release_key.line].into_boxed_slice());
    let night_keys: &'static [&'static str] = Box::leak(vec![nightly_key.line].into_boxed_slice());

    // 1. On Stable 0.5.2, nightly is ignored; switching to Nightly offers & installs nightly-abcdef1.
    let image = temp_image("nightly-good");
    let mut updater = Updater::with(
        Product::Freya,
        "0.5.2",
        None,
        feed.clone(),
        rel_keys,
        night_keys,
        Some(image_target(&image)),
    );
    updater.check(true, None);
    wait(&mut updater);
    assert!(matches!(updater.state(), State::UpToDate));

    updater.set_channel(UpdateChannel::Nightly);
    updater.check(true, None);
    wait(&mut updater);
    let State::Available(release) = updater.state() else {
        panic!("nightly should be offered, not {:?}", updater.state());
    };
    assert_eq!(release.display_version(), "nightly-abcdef1");
    assert_eq!(release.asset_version(), "nightly-abcdef1");
    updater.install();
    wait(&mut updater);
    assert!(matches!(updater.state(), State::Installed(_)));
    assert_eq!(std::fs::read(&image).unwrap(), pkg);

    // 2. Once running nightly-abcdef1, checking Nightly reports UpToDate (no infinite loop).
    let mut on_nightly = Updater::with(
        Product::Freya,
        "0.5.2",
        Some("abcdef1234567890"),
        feed.clone(),
        rel_keys,
        night_keys,
        Some(image_target(&image)),
    );
    assert_eq!(on_nightly.current_display(), "nightly-abcdef1");
    on_nightly.set_channel(UpdateChannel::Nightly);
    on_nightly.check(true, None);
    wait(&mut on_nightly);
    assert!(matches!(on_nightly.state(), State::UpToDate));

    // 3. Switching back from Nightly to Stable offers 0.5.2 so the user can return to Stable.
    on_nightly.set_channel(UpdateChannel::Stable);
    on_nightly.check(true, None);
    wait(&mut on_nightly);
    let State::Available(release) = on_nightly.state() else {
        panic!(
            "stable 0.5.2 should be offered when leaving nightly, not {:?}",
            on_nightly.state()
        );
    };
    assert_eq!(release.display_version(), "0.5.2");
    on_nightly.install();
    wait(&mut on_nightly);
    assert!(matches!(on_nightly.state(), State::Installed(_)));
    assert_eq!(std::fs::read(&image).unwrap(), stable_pkg);
}

#[test]
fn cross_channel_signatures_and_missing_keys_fail_closed() {
    let release_key = Key::new();
    let nightly_key = Key::new();
    let rel_keys: &'static [&'static str] = Box::leak(vec![release_key.line].into_boxed_slice());
    let night_keys: &'static [&'static str] = Box::leak(vec![nightly_key.line].into_boxed_slice());

    // 1. A nightly release signed with the release key (wrong key) or release namespace must fail.
    let nightly_file = image_target(Path::new("/x/Freya.AppImage")).asset("nightly-deadbee");
    let pkg = b"forged nightly";
    let sums = format!("{}  {nightly_file}\n", sha256_hex(pkg));
    let wrong_key_sig = release_key.sign_in(sums.as_bytes(), signing::NIGHTLY_NAMESPACE);
    let wrong_ns_sig = nightly_key.sign_in(sums.as_bytes(), signing::NAMESPACE);

    // Also test replay protection: a validly signed SHA256SUMS from an older nightly commit
    // (`1111111`) replayed onto a newer nightly tag (`deadbee`) must fail because the per-commit
    // asset filename does not match.
    let older_nightly_file = image_target(Path::new("/x/Freya.AppImage")).asset("nightly-1111111");
    let older_sums = format!("{}  {older_nightly_file}\n", sha256_hex(pkg));
    let older_sig = nightly_key.sign_in(older_sums.as_bytes(), signing::NIGHTLY_NAMESPACE);

    for (label, sums_body, sig, expected_err) in [
        (
            "wrong-key",
            sums.as_str(),
            wrong_key_sig,
            "not signed by Freya's nightly key",
        ),
        (
            "wrong-ns",
            sums.as_str(),
            wrong_ns_sig,
            "not signed by Freya's nightly key",
        ),
        (
            "replayed-older-commit",
            older_sums.as_str(),
            older_sig,
            "SHA256SUMS lists no",
        ),
    ] {
        let server = Server::new();
        let asset = |name: &str| {
            serde_json::json!({
                "name": name,
                "browser_download_url": server.url(&format!("/files/{name}")),
            })
        };
        let releases = serde_json::json!([
            {
                "tag_name": "nightly-20261220-125530-deadbee",
                "target_commitish": "deadbeef1234567890",
                "prerelease": true,
                "html_url": "https://example.com/nightly",
                "assets": [asset(&nightly_file), asset("SHA256SUMS"), asset("SHA256SUMS.sig")]
            }
        ]);
        let feed = server.url("/releases");
        server.serve(vec![
            ("/releases".to_owned(), releases.to_string().into_bytes()),
            (format!("/files/{nightly_file}"), pkg.to_vec()),
            (
                "/files/SHA256SUMS".to_owned(),
                sums_body.as_bytes().to_vec(),
            ),
            ("/files/SHA256SUMS.sig".to_owned(), sig.into_bytes()),
        ]);

        let image = temp_image(&format!("nightly-{label}"));
        let mut updater = Updater::with(
            Product::Freya,
            "0.5.3",
            None,
            feed,
            rel_keys,
            night_keys,
            Some(image_target(&image)),
        );
        updater.set_channel(UpdateChannel::Nightly);
        updater.check(true, None);
        wait(&mut updater);
        updater.install();
        wait(&mut updater);
        let State::Failed(error) = updater.state() else {
            panic!("{label}: expected failure, got {:?}", updater.state());
        };
        assert!(error.contains(expected_err), "{label}: {error}");
        assert_eq!(std::fs::read(&image).unwrap(), b"old Freya");
    }

    // 2. A stable release signed with the nightly key must fail.
    let stable_file = image_target(Path::new("/x/Freya.AppImage")).asset("9.0.0");
    let stable_pkg = b"forged stable";
    let stable_sums = format!("{}  {stable_file}\n", sha256_hex(stable_pkg));
    let forged_sig = nightly_key.sign_in(stable_sums.as_bytes(), signing::NAMESPACE);
    let server = Server::new();
    let asset = |name: &str| {
        serde_json::json!({
            "name": name,
            "browser_download_url": server.url(&format!("/files/{name}")),
        })
    };
    let releases = serde_json::json!([
        {
            "tag_name": "v9.0.0",
            "html_url": "https://example.com/v9.0.0",
            "assets": [asset(&stable_file), asset("SHA256SUMS"), asset("SHA256SUMS.sig")]
        }
    ]);
    let feed = server.url("/releases");
    server.serve(vec![
        ("/releases".to_owned(), releases.to_string().into_bytes()),
        (format!("/files/{stable_file}"), stable_pkg.to_vec()),
        ("/files/SHA256SUMS".to_owned(), stable_sums.into_bytes()),
        ("/files/SHA256SUMS.sig".to_owned(), forged_sig.into_bytes()),
    ]);

    let image = temp_image("stable-forged");
    let mut updater = Updater::with(
        Product::Freya,
        "0.5.3",
        None,
        feed.clone(),
        rel_keys,
        night_keys,
        Some(image_target(&image)),
    );
    updater.check(true, None);
    wait(&mut updater);
    updater.install();
    wait(&mut updater);
    let State::Failed(error) = updater.state() else {
        panic!("expected failure, got {:?}", updater.state());
    };
    assert!(
        error.contains("not signed by Freya's release key"),
        "{error}"
    );
    assert_eq!(std::fs::read(&image).unwrap(), b"old Freya");

    // 3. Empty key lists fail closed (cannot self-install).
    let no_keys = Updater::with(
        Product::Freya,
        "0.5.3",
        None,
        feed,
        &[],
        &[],
        Some(image_target(&image)),
    );
    assert!(!no_keys.can_install());
}

#[test]
fn checks_once_a_day() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10 * 24 * 60 * 60);
    let secs = |d: u64| Some(10 * 24 * 60 * 60 - d);
    assert!(due(None, now));
    assert!(!due(secs(60 * 60), now));
    assert!(due(secs(24 * 60 * 60), now));
}

#[test]
fn the_server_is_released_as_freya_server() {
    let target = Target {
        product: Product::Server,
        place: Place::AppImage("/x/FreyaServer.AppImage".into()),
    };
    assert_eq!(
        target.asset("9.0.0"),
        format!(
            "FreyaServer-9.0.0-linux-{}.AppImage",
            std::env::consts::ARCH
        )
    );
}
