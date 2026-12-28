//! Freya's releases on GitHub: which one is newest, and its files, checked against the
//! release's `SHA256SUMS` after that list's signature is checked.

use std::io::Read;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::{UpdateChannel, signing};

/// Where Freya is released.
pub const REPOSITORY: &str = "alexvikman/freya";
/// Points Freya at another list of releases, in the shape of GitHub's, to try a release before
/// it is published. Its files must still be signed with a key built into Freya.
const FEED_VARIABLE: &str = "FREYA_UPDATE_FEED";
const MAX_FEED: u64 = 4 << 20;
const MAX_SUMS: u64 = 1 << 20;
const MAX_SIGNATURE: u64 = 64 << 10;
/// Far above any Freya package; stops a download that never ends.
const MAX_PACKAGE: u64 = 512 << 20;

#[derive(Clone, Debug, Deserialize)]
pub struct Release {
    pub tag_name: String,
    /// Commit SHA the release targets, used to identify rolling nightly builds.
    #[serde(default)]
    pub target_commitish: String,
    /// ISO-8601 publication timestamp from GitHub Releases.
    #[serde(default)]
    pub published_at: String,
    /// The release notes, in Markdown.
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    /// The release's page.
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
}

impl Release {
    /// Whether this release is a nightly pre-release (`nightly` or `nightly-YYYYMMDD-HHMMSS-<sha>`).
    pub fn is_nightly(&self) -> bool {
        self.tag_name == "nightly" || self.tag_name.starts_with("nightly-")
    }

    /// The first 7 lowercase hex characters of the commit targeted by a nightly release.
    pub fn nightly_short_sha(&self) -> Option<String> {
        parse_nightly_tag(&self.tag_name, &self.target_commitish).map(|(_, commit)| commit)
    }

    /// Version token used in release asset filenames: `"0.2.0"` for `v0.2.0`,
    /// `"nightly-abcdef1"` for a versioned immutable nightly tag (`nightly-YYYYMMDD-HHMMSS-abcdef1`),
    /// or `"nightly"` for a legacy single `nightly` tag.
    pub fn asset_version(&self) -> String {
        if self.is_nightly() {
            match self.nightly_short_sha() {
                Some(short) if self.tag_name != "nightly" => format!("nightly-{short}"),
                _ => "nightly".to_owned(),
            }
        } else {
            version(&self.tag_name).unwrap_or(&self.tag_name).to_owned()
        }
    }

    /// Human-readable version label shown in UI and compared after restart:
    /// `"0.5.2"` for stable releases, `"nightly-5f46275"` for nightly builds.
    pub fn display_version(&self) -> String {
        if self.is_nightly() {
            match self.nightly_short_sha() {
                Some(short) => format!("nightly-{short}"),
                None => "nightly".to_owned(),
            }
        } else {
            self.version().to_owned()
        }
    }

    /// `0.2.0` for the tag `v0.2.0`.
    pub fn version(&self) -> &str {
        version(&self.tag_name).unwrap_or(&self.tag_name)
    }

    /// Whether this release should be offered to a build running `current_semver` (and
    /// `current_nightly_commit`, if built as a nightly) on `channel`.
    pub fn is_update_for(
        &self,
        current_semver: &str,
        current_nightly_commit: Option<&str>,
        channel: UpdateChannel,
    ) -> bool {
        let running_short = current_nightly_commit.and_then(short_sha);
        match channel {
            UpdateChannel::Stable => {
                if self.is_nightly() || self.prerelease || version(&self.tag_name).is_none() {
                    return false;
                }
                // Switching from a nightly build back to Stable offers the latest stable release
                // even when its semver matches the running build's Cargo version.
                if running_short.is_some() {
                    return true;
                }
                is_newer(self.version(), current_semver)
            }
            UpdateChannel::Nightly => {
                if self.is_nightly() {
                    match (self.nightly_short_sha(), running_short) {
                        (Some(avail), Some(running)) => avail != running,
                        (Some(_), None) => true,
                        // Without a commit SHA on the release we can still offer nightly to stable
                        // installs, but avoid looping once already on a nightly build.
                        (None, None) => true,
                        (None, Some(_)) => false,
                    }
                } else {
                    is_newer(self.version(), current_semver)
                }
            }
        }
    }

    fn asset(&self, name: &str) -> Result<&Asset> {
        self.assets
            .iter()
            .find(|asset| asset.name == name)
            .with_context(|| format!("the release has no {name}"))
    }
}

/// First 7 lowercase hex characters of a commit SHA, if valid.
pub fn short_sha(sha: &str) -> Option<String> {
    let sha = sha.trim();
    (sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| sha[..7].to_ascii_lowercase())
}

/// The version of a release tag: `0.2.0` for `v0.2.0`. Other tags are not Freya releases.
pub fn version(tag: &str) -> Option<&str> {
    let version = tag.strip_prefix('v')?;
    let parts: Vec<&str> = version.split('.').collect();
    let numbers = parts
        .iter()
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    (parts.len() == 3 && numbers).then_some(version)
}

fn version_key(version: &str) -> Vec<u64> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// Whether `latest` is a newer version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    version_key(latest) > version_key(current)
}

/// The list of releases: GitHub's, or the one `FREYA_UPDATE_FEED` names.
pub fn feed_url() -> String {
    std::env::var(FEED_VARIABLE).unwrap_or_else(|_| {
        format!("https://api.github.com/repos/{REPOSITORY}/releases?per_page=30")
    })
}

pub fn agent_for(feed: &str) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(600)))
        .https_only(feed.starts_with("https://"))
        .user_agent(concat!("Freya/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Parses a versioned immutable nightly tag (`nightly-YYYYMMDD-HHMMSS-<sha>`) or legacy `nightly`
/// tag into a deterministic lexicographical sort key and 7-char lowercase commit SHA.
fn parse_nightly_tag(tag: &str, target_commitish: &str) -> Option<(String, String)> {
    if tag == "nightly" {
        return Some(("0".to_owned(), short_sha(target_commitish)?));
    }
    let rest = tag.strip_prefix("nightly-")?;
    let mut parts = rest.split('-');
    let date = parts.next()?;
    let time = parts.next()?;
    let commit_part = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let is_digits = |s: &str, len: usize| s.len() == len && s.bytes().all(|b| b.is_ascii_digit());
    if !is_digits(date, 8) || !is_digits(time, 6) {
        return None;
    }
    let commit = short_sha(commit_part)?;
    Some((format!("1-{date}-{time}"), commit))
}

/// Selects the candidate release for `channel` from a list of GitHub Releases, leaving out drafts.
///
/// - [`UpdateChannel::Stable`] picks only the highest published semver tag (`vX.Y.Z`) that is not a
///   pre-release.
/// - [`UpdateChannel::Nightly`] always picks the newest published nightly pre-release ordered
///   deterministically by its versioned tag timestamp (`nightly-YYYYMMDD-HHMMSS-<sha>`, never
///   comparing `published_at` against stable releases). It falls back to the latest stable release
///   only when no published nightly release exists at all.
pub(crate) fn select_release(releases: &[Release], channel: UpdateChannel) -> Option<Release> {
    let stable = releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease && version(&r.tag_name).is_some())
        .max_by_key(|r| version_key(r.version()))
        .cloned();
    if channel == UpdateChannel::Stable {
        return stable;
    }
    let nightlies: Vec<&Release> = releases
        .iter()
        .filter(|r| !r.draft && r.is_nightly())
        .collect();
    if !nightlies.is_empty() {
        return nightlies
            .into_iter()
            .filter_map(|r| {
                let (order, _) = parse_nightly_tag(&r.tag_name, &r.target_commitish)?;
                Some((order, r))
            })
            .max_by(|(a, _), (b, _)| a.cmp(b))
            .map(|(_, r)| r.clone());
    }
    stable
}

/// The newest published release for `channel`, leaving out drafts.
pub fn latest_for(
    agent: &ureq::Agent,
    feed: &str,
    channel: UpdateChannel,
) -> Result<Option<Release>> {
    let text = get(agent, feed, MAX_FEED, |_, _| {})?;
    let releases: Vec<Release> =
        serde_json::from_slice(&text).context("the list of releases is not as expected")?;
    Ok(select_release(&releases, channel))
}

/// Downloads `file` of `release`, after checking the signature of the release's `SHA256SUMS`
/// against the appropriate signing keys and namespace, and then the file against its line there.
/// `progress` is told the bytes downloaded and, when known, the size.
pub fn download_verified(
    agent: &ureq::Agent,
    release: &Release,
    file: &str,
    release_keys: &[&str],
    nightly_keys: &[&str],
    progress: impl FnMut(u64, Option<u64>),
) -> Result<Vec<u8>> {
    let (keys, namespace, label) = if release.is_nightly() {
        (nightly_keys, signing::NIGHTLY_NAMESPACE, "nightly")
    } else {
        (release_keys, signing::NAMESPACE, "release")
    };
    let sums = get(
        agent,
        &release.asset("SHA256SUMS")?.browser_download_url,
        MAX_SUMS,
        |_, _| {},
    )?;
    let signature = get(
        agent,
        &release.asset("SHA256SUMS.sig")?.browser_download_url,
        MAX_SIGNATURE,
        |_, _| {},
    )?;
    let signature = String::from_utf8(signature).context("the signature is not text")?;
    signing::verify(&sums, &signature, namespace, keys)
        .with_context(|| format!("SHA256SUMS is not signed by Freya's {label} key"))?;
    let sums = String::from_utf8(sums).context("SHA256SUMS is not text")?;
    let expected =
        checksum_for(&sums, file).with_context(|| format!("SHA256SUMS lists no {file}"))?;
    let bytes = get(
        agent,
        &release.asset(file)?.browser_download_url,
        MAX_PACKAGE,
        progress,
    )?;
    let actual = sha256_hex(&bytes);
    if actual != expected {
        bail!("{file} is not the file that was released (SHA-256 {actual}, expected {expected})");
    }
    Ok(bytes)
}

/// Downloads at most `limit` bytes.
fn get(
    agent: &ureq::Agent,
    url: &str,
    limit: u64,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<Vec<u8>> {
    let mut response = agent
        .get(url)
        .header(
            "Accept",
            "application/vnd.github+json, application/octet-stream",
        )
        .call()
        .with_context(|| format!("could not download {url}"))?;
    let size = response.body().content_length();
    let mut reader = response.body_mut().as_reader();
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 64 << 10];
    loop {
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
        if bytes.len() as u64 > limit {
            bail!("{url} is larger than expected");
        }
        progress(bytes.len() as u64, size);
    }
    Ok(bytes)
}

/// The checksum `SHA256SUMS` gives for `file`, from lines as `sha256sum` writes them.
fn checksum_for(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, name) = line.split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == file).then(|| hash.to_ascii_lowercase())
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Release notes as plain text: Markdown headings, emphasis and code marks taken out, list
/// items as bullets.
pub fn plain_notes(markdown: &str) -> String {
    markdown
        .lines()
        .map(|line| {
            let line = line.trim_end();
            let line = line.trim_start_matches('#').trim_start();
            let line = match line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
                Some(item) => format!("• {item}"),
                None => line.to_owned(),
            };
            line.replace("**", "").replace('`', "")
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_versions_from_tags() {
        assert_eq!(version("v0.2.0"), Some("0.2.0"));
        assert_eq!(version("v10.0.12"), Some("10.0.12"));
        for tag in ["0.2.0", "v0.2", "v0.2.0-beta", "v0..1", "nightly"] {
            assert_eq!(version(tag), None, "{tag}");
        }
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.0"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.2.0"));
    }

    #[test]
    fn finds_checksums_and_flattens_notes() {
        let sums = "AB12  Freya-0.2.0-macos-aarch64.app.zip\ncd34 *Freya-0.2.0.dmg\n";
        assert_eq!(
            checksum_for(sums, "Freya-0.2.0-macos-aarch64.app.zip").as_deref(),
            Some("ab12")
        );
        assert_eq!(
            checksum_for(sums, "Freya-0.2.0.dmg").as_deref(),
            Some("cd34")
        );
        assert_eq!(checksum_for(sums, "Freya-0.2.0"), None);
        assert_eq!(
            plain_notes("## Changes\n\n- **Faster** search\n* `--version` works\n"),
            "Changes\n\n• Faster search\n• --version works"
        );
    }

    fn make_release(
        tag: &str,
        target_commitish: &str,
        published_at: &str,
        draft: bool,
        prerelease: bool,
    ) -> Release {
        Release {
            tag_name: tag.to_owned(),
            target_commitish: target_commitish.to_owned(),
            published_at: published_at.to_owned(),
            body: None,
            draft,
            prerelease,
            html_url: format!("https://example.com/{tag}"),
            assets: Vec::new(),
        }
    }

    #[test]
    fn stable_channel_picks_highest_published_semver_only() {
        let releases = vec![
            make_release("v1.0.0", "", "2026-12-20T00:00:00Z", true, false),
            make_release("v2.0.0", "", "2026-12-20T00:00:00Z", false, true),
            make_release(
                "nightly",
                "abcdef1234567",
                "2026-12-20T00:00:00Z",
                false,
                true,
            ),
            make_release("v0.9.9", "", "2026-12-18T00:00:00Z", false, false),
            make_release("v0.10.0", "", "2026-12-19T00:00:00Z", false, false),
        ];
        let picked = select_release(&releases, UpdateChannel::Stable).unwrap();
        assert_eq!(picked.tag_name, "v0.10.0");
    }

    #[test]
    fn nightly_channel_prefers_newest_versioned_nightly_even_when_stable_has_newer_published_at() {
        // Manually approved stable releases can carry a newer published_at than nightly builds.
        // Nightly must still pick the newest versioned nightly ordered by tag timestamp.
        let releases = vec![
            make_release("v0.5.3", "", "2026-12-21T12:00:00Z", false, false),
            make_release(
                "nightly-20261220-090000-1111111",
                "1111111234567890abcdef1234567890abcdef12",
                "2026-12-20T09:00:00Z",
                false,
                true,
            ),
            make_release(
                "nightly-20261220-125530-abcdef1",
                "abcdef1234567890abcdef1234567890abcdef12",
                "2026-12-20T12:55:30Z",
                false,
                true,
            ),
            make_release(
                "nightly",
                "0000000234567890abcdef1234567890abcdef12",
                "2026-12-21T23:59:59Z",
                false,
                true,
            ),
        ];
        let picked = select_release(&releases, UpdateChannel::Nightly).unwrap();
        assert_eq!(picked.tag_name, "nightly-20261220-125530-abcdef1");
        assert_eq!(picked.display_version(), "nightly-abcdef1");
    }

    #[test]
    fn nightly_channel_does_not_fall_back_to_stable_on_unparseable_nightly_tag() {
        let releases = vec![
            make_release("v0.5.3", "", "2026-12-20T00:00:00Z", false, false),
            make_release(
                "nightly-invalid",
                "main",
                "2026-12-20T00:00:00Z",
                false,
                true,
            ),
        ];
        assert!(select_release(&releases, UpdateChannel::Nightly).is_none());
    }

    #[test]
    fn nightly_channel_falls_back_to_stable_only_when_no_published_nightly_exists() {
        let releases = vec![
            make_release(
                "nightly-20261220-125530-abcdef1",
                "abcdef1234567",
                "2026-12-20T00:00:00Z",
                true,
                true,
            ),
            make_release("v0.5.2", "", "2026-12-19T00:00:00Z", false, false),
            make_release("v0.5.3", "", "2026-12-20T00:00:00Z", false, false),
        ];
        let picked = select_release(&releases, UpdateChannel::Nightly).unwrap();
        assert_eq!(picked.tag_name, "v0.5.3");
    }

    #[test]
    fn channel_switching_offers_updates_in_both_directions_even_when_semver_matches() {
        let stable = make_release("v0.5.3", "", "2026-12-21T00:00:00Z", false, false);
        let nightly = make_release(
            "nightly-20261220-125530-abcdef1",
            "abcdef1234567890abcdef1234567890abcdef12",
            "2026-12-01T00:00:00Z",
            false,
            true,
        );

        // Stable 0.5.3 -> Nightly offers nightly.
        assert!(nightly.is_update_for("0.5.3", None, UpdateChannel::Nightly));
        // Already on nightly-abcdef1 -> Nightly does not re-offer the same commit.
        assert!(!nightly.is_update_for("0.5.3", Some("abcdef1234567890"), UpdateChannel::Nightly));
        // Already on an older nightly -> Nightly offers the newer commit.
        assert!(nightly.is_update_for("0.5.3", Some("1111111234567890"), UpdateChannel::Nightly));
        // Nightly 0.5.3 -> Stable offers v0.5.3 even though Cargo semver matches!
        assert!(stable.is_update_for("0.5.3", Some("abcdef1234567890"), UpdateChannel::Stable));
        // Stable 0.5.3 -> Stable does not re-offer v0.5.3.
        assert!(!stable.is_update_for("0.5.3", None, UpdateChannel::Stable));
    }
}
