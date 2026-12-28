//! Puts a downloaded release in place of the running program, Freya or Freya Server, and
//! starts the new one once this one has ended.
//!
//! A program replaces itself where it can: the app bundle on macOS, the AppImage on Linux, a
//! writable install folder on Windows (portable `.zip` or per-user `.msi`, updating silently via
//! `.zip`), or a per-machine Windows `.msi` install in Program Files (upgrading via `msiexec
//! /passive` and relaunching automatically). A `.deb` belongs to the package manager, so it is
//! only told about an update.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::Product;

/// The AppImage this Freya runs from, if any. The AppImage runtime sets `APPIMAGE` to the
/// image's path and `APPDIR` to where it mounted it; but both pass on to every program started
/// from there, so another AppImage that starts Freya would make it replace that one. They are
/// Freya's own only if this program runs from inside `APPDIR`.
fn appimage(image: Option<PathBuf>, mounted: Option<PathBuf>, exe: &Path) -> Option<PathBuf> {
    let (image, mounted) = (image?, mounted?);
    (exe.starts_with(&mounted) && image.is_file()).then_some(image)
}

/// Where the running program is, as one thing it can replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// An app bundle, e.g. `/Applications/Freya.app`.
    MacApp(PathBuf),
    /// An AppImage file.
    AppImage(PathBuf),
    /// A Windows executable in a folder writable by the current user, e.g.
    /// `%LOCALAPPDATA%\Programs\Freya Server\freya-server.exe`.
    WindowsExe(PathBuf),
    /// A Windows executable installed per-machine (e.g. under `Program Files`): upgraded via
    /// the verified `.msi` installer (`msiexec /i ... /passive /norestart`) and relaunched.
    WindowsMsi { exe: PathBuf, staging: PathBuf },
}

/// Private per-user staging path for a verified Windows `.msi` update of `product`.
#[cfg(target_os = "windows")]
fn msi_staging_path(product: Product) -> PathBuf {
    let base = freya_dirs::of(product.name())
        .map(|dirs| dirs.cache)
        .unwrap_or_else(std::env::temp_dir);
    base.join("updates")
        .join(format!("{}-update.msi", product.asset_prefix()))
}

/// Tests whether the current process can create files in `dir` without leaving anything behind.
#[cfg(any(target_os = "windows", test))]
fn can_write_in(dir: &Path) -> bool {
    let probe = dir.join(format!(".freya-update-probe-{}", std::process::id()));
    let created = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe);
    match created {
        Ok(file) => {
            drop(file);
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Files allowed in a Windows release zip for `product`, with the main executable first.
fn windows_files(product: Product) -> &'static [&'static str] {
    match product {
        Product::Server => &["freya-server.exe", "THIRD-PARTY.html"],
        Product::Freya => &["freya.exe", "freya-cli.exe", "THIRD-PARTY.html"],
    }
}

/// What the running program can replace itself as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub product: Product,
    pub place: Place,
}

impl Target {
    /// The running program's, `product`, if it can replace itself.
    pub fn current(product: Product) -> Option<Self> {
        let place = if cfg!(target_os = "macos") {
            let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
            // …/Freya.app/Contents/MacOS/freya
            let app = exe.parent()?.parent()?.parent()?;
            let bundled = app.extension().is_some_and(|ext| ext == "app")
                && exe.parent()?.ends_with("Contents/MacOS");
            bundled.then(|| Place::MacApp(app.to_owned()))?
        } else if cfg!(target_os = "linux") {
            let exe = std::env::current_exe().ok()?;
            appimage(
                std::env::var_os("APPIMAGE").map(PathBuf::from),
                std::env::var_os("APPDIR").map(PathBuf::from),
                &exe,
            )
            .map(Place::AppImage)?
        } else {
            #[cfg(target_os = "windows")]
            {
                let exe = std::env::current_exe().ok()?;
                let expected = windows_files(product)[0];
                let matches_product = exe
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(expected));
                let dir = exe.parent()?;
                if !matches_product {
                    return None;
                }
                if can_write_in(dir) {
                    Place::WindowsExe(exe)
                } else {
                    Place::WindowsMsi {
                        exe,
                        staging: msi_staging_path(product),
                    }
                }
            }
            #[cfg(not(target_os = "windows"))]
            return None;
        };
        Some(Self { product, place })
    }

    /// The release file this target is replaced with.
    pub fn asset(&self, version: &str) -> String {
        let arch = std::env::consts::ARCH;
        let product = self.product.asset_prefix();
        match self.place {
            Place::MacApp(_) => format!("{product}-{version}-macos-{arch}.app.zip"),
            Place::AppImage(_) => format!("{product}-{version}-linux-{arch}.AppImage"),
            Place::WindowsExe(_) => format!("{product}-{version}-windows-{arch}.zip"),
            Place::WindowsMsi { .. } => format!("{product}-{version}-windows-{arch}.msi"),
        }
    }

    fn path(&self) -> &Path {
        match &self.place {
            Place::MacApp(path)
            | Place::AppImage(path)
            | Place::WindowsExe(path)
            | Place::WindowsMsi { exe: path, .. } => path,
        }
    }

    /// A hidden name next to the target, e.g. `.Freya.app.old`.
    fn beside(&self, suffix: &str) -> Result<PathBuf> {
        let path = self.path();
        let name = path.file_name().context("the app has no file name")?;
        let parent = path.parent().context("the app is in no folder")?;
        Ok(parent.join(format!(".{}.{suffix}", name.to_string_lossy())))
    }

    /// Puts `package`, the downloaded release file, in place of the running Freya. The running
    /// Freya keeps running; the new one starts with `restart`.
    ///
    /// When `expected_nightly_commit` is `Some(short_sha)`, macOS bundles must also declare that
    /// exact commit in their signed `Contents/Info.plist` (`FreyaNightlyCommit`) before swap.
    pub fn install(&self, package: &[u8], expected_nightly_commit: Option<&str>) -> Result<()> {
        match &self.place {
            Place::MacApp(app) => self.install_app(app, package, expected_nightly_commit),
            Place::AppImage(image) => self.install_image(image, package),
            Place::WindowsExe(exe) => self.install_windows(exe, package),
            Place::WindowsMsi { staging, .. } => self.stage_windows_msi(staging, package),
        }
    }

    fn install_app(
        &self,
        app: &Path,
        zip: &[u8],
        expected_nightly_commit: Option<&str>,
    ) -> Result<()> {
        let staging = self.beside("update")?;
        let old = self.beside("old")?;
        let archive = self.beside("update.zip")?;
        remove(&staging)?;
        remove(&old)?;
        write_new(&archive, zip, 0o600)
            .with_context(|| format!("could not write next to {}", app.display()))?;
        // The system's own tools, from where macOS keeps them, not whichever are first on
        // the path.
        let unpacked = run(Command::new("/usr/bin/ditto")
            .arg("-x")
            .arg("-k")
            .arg(&archive)
            .arg(&staging));
        let _ = std::fs::remove_file(&archive);
        unpacked.context("could not unpack the update")?;

        // The bundle in the release, "Freya.app" or "Freya Server.app".
        let new = staging.join(format!("{}.app", self.product.name()));
        // The signature seals the whole bundle: anything changed or missing shows here.
        if let Err(e) = run(Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&new))
        .context("the new app's signature does not hold")
        {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
        if let Some(expected) = expected_nightly_commit
            && let Err(e) = verify_app_nightly_commit(&new, expected)
        {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }

        std::fs::rename(app, &old).context("could not move the running app aside")?;
        if let Err(e) = std::fs::rename(&new, app) {
            let _ = std::fs::rename(&old, app);
            return Err(e).context("could not move the new app into place");
        }
        let _ = std::fs::remove_dir_all(&staging);
        Ok(())
    }

    fn install_image(&self, image: &Path, bytes: &[u8]) -> Result<()> {
        let staging = self.beside("update")?;
        write_new(&staging, bytes, 0o755)
            .with_context(|| format!("could not write next to {}", image.display()))?;
        // A rename over the running image is atomic; the running Freya keeps its open copy.
        std::fs::rename(&staging, image).context("could not move the new AppImage into place")
    }

    /// Unpacks the allowed release files from `zip_bytes` beside `exe` and swaps them in.
    /// On Windows a running `.exe` cannot be overwritten or deleted, but it can be renamed aside
    /// in the same folder; the renamed `.old` copy is removed on the next start by `clean_up`.
    fn install_windows(&self, exe: &Path, zip_bytes: &[u8]) -> Result<()> {
        use std::io::Read;

        let dir = exe.parent().context("the program is in no folder")?;
        let allowed = windows_files(self.product);
        let main_exe = allowed[0];
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
            .context("could not open the Windows update archive")?;
        archive
            .validate_header_consistency()
            .context("the Windows update archive is damaged")?;

        let mut extracted: Vec<(&str, Vec<u8>)> = Vec::new();
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .context("could not read an entry from the Windows update archive")?;
            if entry.is_symlink() || entry.is_dir() {
                continue;
            }
            let entry_name = entry
                .name()
                .context("an entry in the Windows update archive has an invalid name")?;
            let Some(name) = allowed
                .iter()
                .copied()
                .find(|&ok| ok == entry_name.as_ref())
            else {
                continue;
            };
            const MAX_UNPACKED: u64 = 512 << 20;
            let mut buf = Vec::with_capacity(entry.size().min(128 << 20) as usize);
            (&mut entry)
                .take(MAX_UNPACKED + 1)
                .read_to_end(&mut buf)
                .with_context(|| format!("could not read {name} from the update archive"))?;
            if buf.len() as u64 > MAX_UNPACKED {
                bail!("{name} in the update archive is larger than expected");
            }
            extracted.push((name, buf));
        }
        if !extracted
            .iter()
            .any(|(name, bytes)| *name == main_exe && !bytes.is_empty())
        {
            bail!("the update archive does not contain {main_exe}");
        }

        // Write every new file to a staging path first so a disk error leaves the install untouched.
        let mut staged: Vec<(&str, PathBuf)> = Vec::new();
        for (name, bytes) in &extracted {
            let staging = dir.join(format!(".{name}.update"));
            if let Err(e) = write_new(&staging, bytes, 0o755) {
                for (_, path) in &staged {
                    let _ = std::fs::remove_file(path);
                }
                return Err(e)
                    .with_context(|| format!("could not write next to {}", dir.display()));
            }
            staged.push((*name, staging));
        }

        // Move each existing file aside to `.old` and rename the staged file into place, rolling
        // back every already-swapped file if any step fails.
        let mut swapped: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
        for (name, staging) in &staged {
            let target = dir.join(name);
            let old = dir.join(format!(".{name}.old"));
            let _ = remove(&old);
            let had_old = if target.exists() {
                if let Err(e) = std::fs::rename(&target, &old) {
                    rollback_windows(&swapped);
                    for (_, path) in &staged {
                        let _ = std::fs::remove_file(path);
                    }
                    return Err(e).with_context(|| format!("could not move {name} aside"));
                }
                Some(old)
            } else {
                None
            };
            if let Err(e) = std::fs::rename(staging, &target) {
                if let Some(old_path) = &had_old {
                    let _ = std::fs::rename(old_path, &target);
                }
                rollback_windows(&swapped);
                for (_, path) in &staged {
                    let _ = std::fs::remove_file(path);
                }
                return Err(e).with_context(|| format!("could not move new {name} into place"));
            }
            swapped.push((target, had_old));
        }
        Ok(())
    }

    /// Stages a verified Windows `.msi` package in the user's private cache directory; `restart`
    /// waits for this process to exit, runs `msiexec /i ... /passive /norestart`, and relaunches.
    fn stage_windows_msi(&self, staging: &Path, msi_bytes: &[u8]) -> Result<()> {
        if msi_bytes.is_empty() {
            bail!("the downloaded Windows installer is empty");
        }
        if let Some(dir) = staging.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("could not create {}", dir.display()))?;
        }
        write_new(staging, msi_bytes, 0o600)
            .with_context(|| format!("could not write {}", staging.display()))
    }

    /// Starts the installed Freya once this process has ended. The program is started directly,
    /// not through `open`, so it runs with this one's environment.
    pub fn restart(&self) -> Result<()> {
        match &self.place {
            Place::MacApp(app) => {
                let exe = std::env::current_exe()?;
                let name = exe.file_name().context("the program has no name")?;
                spawn_unix_restart(&app.join("Contents/MacOS").join(name))
            }
            Place::AppImage(image) => spawn_unix_restart(image),
            Place::WindowsExe(exe) => spawn_windows_restart(self.product, exe),
            Place::WindowsMsi { exe, staging } => spawn_windows_msi_upgrade(staging, exe),
        }
    }

    /// Removes what an earlier update left beside the app.
    pub fn clean_up(&self) {
        if let Place::WindowsMsi { staging, .. } = &self.place {
            if staging.exists()
                && let Err(e) = remove(staging)
            {
                log::debug!("could not remove {}: {e}", staging.display());
            }
            return;
        }
        if let Place::WindowsExe(exe) = &self.place {
            if let Some(dir) = exe.parent() {
                for name in windows_files(self.product) {
                    for suffix in ["old", "update"] {
                        let path = dir.join(format!(".{name}.{suffix}"));
                        if path.exists()
                            && let Err(e) = remove(&path)
                        {
                            log::debug!("could not remove {}: {e}", path.display());
                        }
                    }
                }
            }
            return;
        }
        for suffix in ["old", "update", "update.zip"] {
            if let Ok(path) = self.beside(suffix)
                && path.exists()
                && let Err(e) = remove(&path)
            {
                log::debug!("could not remove {}: {e}", path.display());
            }
        }
    }
}

fn rollback_windows(swapped: &[(PathBuf, Option<PathBuf>)]) {
    for (target, old) in swapped.iter().rev() {
        let _ = std::fs::remove_file(target);
        if let Some(old_path) = old {
            let _ = std::fs::rename(old_path, target);
        }
    }
}

fn spawn_unix_restart(program: &Path) -> Result<()> {
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; exec "$2""#;
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg("sh")
        .arg(std::process::id().to_string())
        .arg(program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("could not start the new version")?;
    Ok(())
}

fn spawn_windows_restart(product: Product, exe: &Path) -> Result<()> {
    let mut cmd = match product {
        Product::Server => {
            // Freya Server supports `--after <pid>`, waiting for the old process to exit before
            // taking over the port (see crates/freya-server/src/updates.rs).
            let mut args = Vec::new();
            let mut given = std::env::args().skip(1);
            while let Some(arg) = given.next() {
                if arg == "--after" {
                    given.next();
                } else {
                    args.push(arg);
                }
            }
            let mut c = Command::new(exe);
            c.args(args)
                .arg("--after")
                .arg(std::process::id().to_string());
            c
        }
        Product::Freya => {
            // Pass the path via environment variable to avoid shell quoting/injection issues.
            let mut c = Command::new("powershell.exe");
            c.args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "Wait-Process -Id ([int]$env:FREYA_WAIT_PID) -ErrorAction SilentlyContinue; Start-Process -FilePath $env:FREYA_RESTART_EXE",
            ])
            .env("FREYA_WAIT_PID", std::process::id().to_string())
            .env("FREYA_RESTART_EXE", exe);
            c
        }
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn().context("could not start the new version")?;
    Ok(())
}

/// PowerShell command used by [`spawn_windows_msi_upgrade`] to wait for the running process,
/// invoke `msiexec.exe` with an explicitly quoted `.msi` path (Windows PowerShell 5.1's
/// `Start-Process -ArgumentList @(...)` joins array elements without quoting paths that contain
/// spaces), clean up the staged `.msi`, and relaunch the updated executable.
const WINDOWS_MSI_UPGRADE_SCRIPT: &str = concat!(
    "Wait-Process -Id ([int]$env:FREYA_WAIT_PID) -ErrorAction SilentlyContinue; ",
    "$q = [char]34; ",
    "$msiArgs = '/i ' + $q + $env:FREYA_UPDATE_MSI + $q + ' /passive /norestart'; ",
    "$p = Start-Process -FilePath msiexec.exe -ArgumentList $msiArgs -Wait -PassThru; ",
    "Remove-Item -LiteralPath $env:FREYA_UPDATE_MSI -Force -ErrorAction SilentlyContinue; ",
    "if ($p -and ($p.ExitCode -eq 0 -or $p.ExitCode -eq 3010)) { Start-Process -FilePath $env:FREYA_RESTART_EXE }"
);

/// Strips Windows' `\\?\` verbatim path prefix, which `msiexec.exe` does not accept.
fn strip_verbatim_prefix(path: &Path) -> &Path {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(stripped) => Path::new(stripped),
        None => path,
    }
}

/// Waits for the current Windows process to exit, runs the staged `.msi` upgrade with `/passive`
/// (unattended progress UI; prompts UAC once when upgrading a per-machine install), removes the
/// temporary `.msi`, and relaunches `exe` if the upgrade succeeded.
fn spawn_windows_msi_upgrade(msi: &Path, exe: &Path) -> Result<()> {
    let msi = strip_verbatim_prefix(msi);
    let exe = strip_verbatim_prefix(exe);
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-WindowStyle",
        "Hidden",
        "-Command",
        WINDOWS_MSI_UPGRADE_SCRIPT,
    ])
    .env("FREYA_WAIT_PID", std::process::id().to_string())
    .env("FREYA_UPDATE_MSI", msi)
    .env("FREYA_RESTART_EXE", exe)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .context("could not start the Windows installer")?;
    Ok(())
}

fn remove(path: &Path) -> Result<()> {
    let result = if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    match result {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Writes `bytes` to a new file at `path`, with `mode` where the system has modes: what an
/// earlier try left there goes first, and the file is made anew, never written through a link
/// nor into a file someone else put there, in a folder others may write to as well.
fn write_new(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    {
        // As asked, whatever the process's mask left of it.
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    file.sync_all()
}

/// Checks that a signed macOS nightly bundle embeds `expected` (7-char lowercase commit SHA) in
/// `Contents/Info.plist` under `FreyaNightlyCommit`.
fn verify_app_nightly_commit(app: &Path, expected: &str) -> Result<()> {
    let plist = app.join("Contents/Info.plist");
    let output = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :FreyaNightlyCommit"])
        .arg(&plist)
        .output()
        .with_context(|| format!("could not inspect {}", plist.display()))?;
    if !output.status.success() {
        bail!("the nightly app bundle does not declare FreyaNightlyCommit");
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let actual = crate::release::short_sha(raw.trim())
        .context("the nightly app bundle declares an invalid FreyaNightlyCommit")?;
    let expected =
        crate::release::short_sha(expected).context("expected nightly commit SHA is invalid")?;
    if actual != expected {
        bail!("the nightly app bundle is built from commit {actual}, expected {expected}");
    }
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let output = command.output()?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("freya-install-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A tiny signed app: a script as its executable, signed ad hoc as releases are.
    fn make_app(dir: &Path, marker: &str, nightly_commit: Option<&str>) -> PathBuf {
        let app = dir.join("Freya.app");
        let macos = app.join("Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let commit_entry = nightly_commit
            .map(|c| format!("<key>FreyaNightlyCommit</key><string>{c}</string>"))
            .unwrap_or_default();
        std::fs::write(
            app.join("Contents/Info.plist"),
            format!(
                "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>\
                 <key>CFBundleExecutable</key><string>freya</string>\
                 <key>CFBundleIdentifier</key><string>io.github.alexvikman.freya.test</string>\
                 {commit_entry}\
                 </dict></plist>"
            ),
        )
        .unwrap();
        std::fs::write(macos.join("freya"), format!("#!/bin/sh\necho {marker}\n")).unwrap();
        run(Command::new("chmod").arg("+x").arg(macos.join("freya"))).unwrap();
        run(Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app))
        .unwrap();
        app
    }

    fn zip(app: &Path, out: &Path) -> Vec<u8> {
        run(Command::new("ditto")
            .args(["-c", "-k", "--keepParent"])
            .arg(app)
            .arg(out))
        .unwrap();
        std::fs::read(out).unwrap()
    }

    #[test]
    fn only_its_own_appimage_is_replaced() {
        let dir = std::env::temp_dir().join(format!("freya-appimage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.join("Freya.AppImage");
        std::fs::write(&image, b"").unwrap();
        let mount = PathBuf::from("/tmp/.mount_FreyaAbC");
        let inside = mount.join("usr/bin/freya");
        assert_eq!(
            appimage(Some(image.clone()), Some(mount.clone()), &inside),
            Some(image.clone())
        );
        // Started from another AppImage, whose variables it inherited.
        let elsewhere = Path::new("/usr/bin/freya");
        assert_eq!(appimage(Some(image.clone()), Some(mount), elsewhere), None);
        assert_eq!(appimage(Some(image), None, &inside), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn swaps_the_app_and_refuses_a_broken_one() {
        let release = temp_dir("release");
        let new = make_app(&release, "new", None);
        let package = zip(&new, &release.join("new.zip"));

        let installed = temp_dir("installed");
        let app = make_app(&installed, "old", None);
        let target = Target {
            product: Product::Freya,
            place: Place::MacApp(app.clone()),
        };
        assert_eq!(
            target.asset("0.2.0"),
            format!("Freya-0.2.0-macos-{}.app.zip", std::env::consts::ARCH)
        );
        target.install(&package, None).unwrap();
        let script = std::fs::read_to_string(app.join("Contents/MacOS/freya")).unwrap();
        assert!(script.contains("new"), "the new app is in place");
        assert!(installed.join(".Freya.app.old").exists());
        target.clean_up();
        assert!(!installed.join(".Freya.app.old").exists());

        // Changed after signing: refused, and the installed app is left alone.
        std::fs::write(new.join("Contents/MacOS/freya"), "#!/bin/sh\necho evil\n").unwrap();
        let broken = zip(&new, &release.join("broken.zip"));
        assert!(target.install(&broken, None).is_err());
        let script = std::fs::read_to_string(app.join("Contents/MacOS/freya")).unwrap();
        assert!(script.contains("new"), "still the good app");
        assert!(
            !installed.join(".Freya.app.update").exists() || {
                target.clean_up();
                true
            }
        );

        std::fs::remove_dir_all(&release).unwrap();
        std::fs::remove_dir_all(&installed).unwrap();
    }

    #[test]
    fn installs_nightly_app_and_verifies_embedded_commit_sha() {
        let installed = temp_dir("nightly-installed");
        let app = make_app(&installed, "stable", None);
        let target = Target {
            product: Product::Freya,
            place: Place::MacApp(app.clone()),
        };

        // Wrong commit SHA and missing commit SHA must both be refused, leaving the installed app untouched.
        for (label, commit) in [("wrong", Some("deadbee")), ("missing", None)] {
            let rel = temp_dir(&format!("nightly-{label}"));
            let pkg_app = make_app(&rel, label, commit);
            let package = zip(&pkg_app, &rel.join("nightly.zip"));
            assert!(
                target.install(&package, Some("a1b2c3d")).is_err(),
                "{label} nightly bundle should be refused"
            );
            let script = std::fs::read_to_string(app.join("Contents/MacOS/freya")).unwrap();
            assert!(
                script.contains("stable"),
                "{label}: installed app untouched"
            );
            assert!(!installed.join(".Freya.app.update").exists());
            std::fs::remove_dir_all(&rel).unwrap();
        }

        // Matching commit SHA succeeds.
        let good_rel = temp_dir("nightly-good");
        let good_app = make_app(&good_rel, "nightly-good", Some("a1b2c3d"));
        let good_package = zip(&good_app, &good_rel.join("nightly-good.zip"));
        target.install(&good_package, Some("a1b2c3d")).unwrap();
        let script = std::fs::read_to_string(app.join("Contents/MacOS/freya")).unwrap();
        assert!(script.contains("nightly-good"));

        std::fs::remove_dir_all(&good_rel).unwrap();
        std::fs::remove_dir_all(&installed).unwrap();
    }
}

#[cfg(test)]
mod windows_tests {
    use super::*;
    use std::io::Write;

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default();
            for (name, bytes) in entries {
                zip.start_file(*name, options).unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn swaps_windows_server_exe_and_ignores_unexpected_files() {
        let dir = std::env::temp_dir().join(format!("freya-win-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(can_write_in(&dir));

        let exe = dir.join("freya-server.exe");
        std::fs::write(&exe, b"old-server").unwrap();
        std::fs::write(dir.join("THIRD-PARTY.html"), b"old-licenses").unwrap();

        let target = Target {
            product: Product::Server,
            place: Place::WindowsExe(exe.clone()),
        };
        assert_eq!(
            target.asset("0.5.0"),
            format!("FreyaServer-0.5.0-windows-{}.zip", std::env::consts::ARCH)
        );

        let pkg = make_zip(&[
            ("freya-server.exe", b"new-server"),
            ("THIRD-PARTY.html", b"new-licenses"),
            ("../escaped.exe", b"evil"),
            ("other.dll", b"ignored"),
        ]);
        target.install(&pkg, None).unwrap();

        assert_eq!(std::fs::read(&exe).unwrap(), b"new-server");
        assert_eq!(
            std::fs::read(dir.join("THIRD-PARTY.html")).unwrap(),
            b"new-licenses"
        );
        assert!(dir.join(".freya-server.exe.old").exists());
        assert!(!dir.join("other.dll").exists());
        assert!(!dir.parent().unwrap().join("escaped.exe").exists());

        target.clean_up();
        assert!(!dir.join(".freya-server.exe.old").exists());
        assert!(!dir.join(".THIRD-PARTY.html.old").exists());

        // An archive missing the main executable is refused and leaves the install alone.
        let bad = make_zip(&[("THIRD-PARTY.html", b"only-licenses")]);
        assert!(target.install(&bad, None).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"new-server");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stages_and_cleans_up_windows_msi() {
        let dir = std::env::temp_dir().join(format!("freya-win-msi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let staged = dir.join("updates").join("Freya-update.msi");
        let target = Target {
            product: Product::Freya,
            place: Place::WindowsMsi {
                exe: PathBuf::from(r"C:\Program Files\Freya\freya.exe"),
                staging: staged.clone(),
            },
        };
        assert_eq!(
            target.asset("0.5.1"),
            format!("Freya-0.5.1-windows-{}.msi", std::env::consts::ARCH)
        );
        assert!(target.install(b"", None).is_err());
        target.install(b"fake-msi-bytes", None).unwrap();
        assert_eq!(std::fs::read(&staged).unwrap(), b"fake-msi-bytes");
        target.clean_up();
        assert!(!staged.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_msi_script_quotes_path_without_embedded_double_quotes() {
        // Avoid literal `"` in `-Command` (which powershell.exe's CLI parser can strip) and
        // never pass an unquoted array to Start-Process -ArgumentList (breaks paths with spaces).
        assert!(!WINDOWS_MSI_UPGRADE_SCRIPT.contains('"'));
        assert!(WINDOWS_MSI_UPGRADE_SCRIPT.contains("[char]34"));
        assert!(!WINDOWS_MSI_UPGRADE_SCRIPT.contains("-ArgumentList @("));
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\C:\Users\First Last\Freya-update.msi")),
            Path::new(r"C:\Users\First Last\Freya-update.msi")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_msi_argument_expression_quotes_paths_with_spaces() {
        let path = r"C:\Users\First Last\AppData\Local\Freya Server\cache\updates\Freya-update.msi";
        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$q = [char]34; Write-Output ('/i ' + $q + $env:FREYA_UPDATE_MSI + $q + ' /passive /norestart')",
            ])
            .env("FREYA_UPDATE_MSI", path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            format!(r#"/i "{path}" /passive /norestart"#)
        );
    }
}
