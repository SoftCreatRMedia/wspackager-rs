//! Automatic checks are opt-in per installed executable. Package builds and
//! the Node API never wait for the network.
use crate::VERSION;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

const API: &str = "https://api.github.com/repos/SoftCreatRMedia/wspackager-rs/releases";
const DAY: Duration = Duration::from_secs(86_400);
const LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    id: u64,
    size: u64,
    digest: Option<String>,
}

fn select(release: Release, name: &str) -> io::Result<Option<(Version, Asset)>> {
    let version =
        Version::parse(release.tag_name.trim_start_matches('v')).map_err(io::Error::other)?;
    if release.draft
        || release.prerelease
        || !version.pre.is_empty()
        || !version
            .cmp_precedence(&Version::parse(VERSION).unwrap())
            .is_gt()
    {
        return Ok(None);
    }
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == name)
        .ok_or_else(|| io::Error::other(format!("Release {version} has no {name}")))?;
    if !(1..=LIMIT).contains(&asset.size) || asset.digest.is_none() {
        return Err(io::Error::other("Missing digest or invalid update size"));
    }
    Ok(Some((version, asset)))
}

fn verify(asset: &Asset, data: &[u8]) -> io::Result<()> {
    let digest = format!("sha256:{:x}", Sha256::digest(data));
    if asset.size != data.len() as u64 || asset.digest.as_ref() != Some(&digest) {
        return Err(io::Error::other(
            "Update failed SHA-256 or length verification",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn curl_path() -> io::Result<PathBuf> {
    Ok(crate::windows::system32()?.join("curl.exe"))
}

#[cfg(not(windows))]
fn curl_path() -> io::Result<PathBuf> {
    ["/usr/bin/curl", "/bin/curl", "/usr/local/bin/curl"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .ok_or_else(|| io::Error::other("Install curl to use the updater"))
}

fn fetch(endpoint: &str, accept: &str, limit: u64) -> io::Result<Vec<u8>> {
    // Use the system client by absolute path, ignore .curlrc and permit only HTTPS.
    let mut cmd = Command::new(curl_path()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .args([
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-redirs",
            "4",
            "--connect-timeout",
            "6",
            "--max-time",
            "60",
            "--max-filesize",
            &limit.to_string(),
            "--user-agent",
            concat!("wspackager/", env!("CARGO_PKG_VERSION")),
            "--header",
            &format!("Accept: {accept}"),
            &format!("{API}/{endpoint}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut data = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(limit + 1)
        .read_to_end(&mut data);
    let status = child.wait()?;
    read?;
    if !status.success() || data.len() as u64 > limit {
        return Err(io::Error::other(
            "Unable to download the public GitHub release",
        ));
    }
    Ok(data)
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Install {
    Native,
    #[cfg(windows)]
    Msi,
    #[cfg(target_os = "macos")]
    MacPackage,
    #[cfg(target_os = "linux")]
    AppImage,
    Debian,
    Npm,
}

struct Target {
    path: PathBuf,
    install: Install,
}

impl Target {
    fn current() -> io::Result<Self> {
        let path = env::current_exe()?;
        if env::var_os("WSPACKAGER_NPM").is_some() {
            return Ok(Self {
                path,
                install: Install::Npm,
            });
        }
        #[cfg(windows)]
        if crate::windows::installation().is_some() {
            return Ok(Self {
                path,
                install: Install::Msi,
            });
        }
        #[cfg(target_os = "macos")]
        if path == std::path::Path::new("/usr/local/bin/wspackager")
            && std::path::Path::new("/usr/local/share/doc/wspackager/LICENSE").is_file()
        {
            return Ok(Self {
                path,
                install: Install::MacPackage,
            });
        }
        #[cfg(target_os = "linux")]
        {
            if let (Some(dir), Some(image)) = (env::var_os("APPDIR"), env::var_os("APPIMAGE"))
                && path == PathBuf::from(dir).join("usr/bin/wspackager")
            {
                let image = fs::canonicalize(image)?;
                let mut header = [0; 11];
                File::open(&image)?.read_exact(&mut header)?;
                if &header[8..] != b"AI\x02" {
                    return Err(io::Error::other("Invalid AppImage path"));
                }
                return Ok(Self {
                    path: image,
                    install: Install::AppImage,
                });
            }
            if path == std::path::Path::new("/usr/bin/wspackager")
                && std::path::Path::new("/usr/share/doc/wspackager/copyright").is_file()
            {
                return Ok(Self {
                    path,
                    install: Install::Debian,
                });
            }
        }
        Ok(Self {
            path,
            install: Install::Native,
        })
    }

    fn asset(&self) -> io::Result<String> {
        #[cfg(target_os = "macos")]
        if self.install == Install::MacPackage {
            return Ok("wspackager-darwin-universal.pkg".into());
        }
        let arch = match env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            _ => return Err(io::Error::other("No release binary for this architecture")),
        };
        let platform = match env::consts::OS {
            "windows" => "win32",
            "macos" => "darwin",
            "linux" => "linux",
            _ => return Err(io::Error::other("No release binary for this platform")),
        };
        let suffix = match self.install {
            #[cfg(target_os = "linux")]
            Install::AppImage => ".AppImage",
            Install::Debian => ".deb",
            #[cfg(windows)]
            Install::Msi => ".msi",
            _ => env::consts::EXE_SUFFIX,
        };
        Ok(format!("wspackager-{platform}-{arch}{suffix}"))
    }

    fn state(&self) -> io::Result<PathBuf> {
        crate::update_state::state_path(&self.path)
    }

    fn managed(&self) -> io::Result<()> {
        match self.install {
            Install::Npm => Err(io::Error::other(
                "Update @softcreatr/wspackager through npm.",
            )),
            Install::Debian => Err(io::Error::other(
                "Use the wspackager-update.timer systemd timer for automatic deb updates.",
            )),
            _ => Ok(()),
        }
    }

    fn install(&self, bytes: &[u8]) -> io::Result<()> {
        if self.install == Install::Debian {
            let mut package = tempfile::Builder::new().suffix(".deb").tempfile()?;
            package.write_all(bytes)?;
            if !Command::new("/usr/bin/dpkg")
                .arg("--install")
                .arg(package.path())
                .status()?
                .success()
            {
                return Err(io::Error::other(
                    "dpkg failed. Installing deb updates requires root.",
                ));
            }
            return Ok(());
        }
        self.managed()?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("Invalid executable path"))?;
        let mut file = tempfile::Builder::new()
            .prefix(".wspackager-update-")
            .tempfile_in(parent)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        #[cfg(windows)]
        {
            let temp = file.into_temp_path();
            self_replace::self_replace(&temp)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = self.path.metadata()?.permissions().mode() & 0o777;
            file.as_file()
                .set_permissions(fs::Permissions::from_mode(mode))?;
            file.persist(&self.path).map_err(|e| e.error)?;
        }
        Ok(())
    }

    fn update(&self, apply: bool) -> io::Result<String> {
        self.update_with(apply, fetch)
    }

    fn update_with(
        &self,
        apply: bool,
        fetch: impl Fn(&str, &str, u64) -> io::Result<Vec<u8>>,
    ) -> io::Result<String> {
        if self.install == Install::Npm && apply {
            self.managed()?;
        }
        let name = self.asset()?;
        let release: Release = serde_json::from_slice(&fetch(
            "latest",
            "application/vnd.github+json",
            2 * 1024 * 1024,
        )?)?;
        let Some((version, asset)) = select(release, &name)? else {
            return Ok(format!("wspackager {VERSION} is up to date."));
        };
        if !apply {
            return Ok(format!(
                "wspackager {version} is available (installed {VERSION})."
            ));
        }
        let data = fetch(
            &format!("assets/{}", asset.id),
            "application/octet-stream",
            asset.size,
        )?;
        verify(&asset, &data)?;
        #[cfg(windows)]
        if self.install == Install::Msi {
            // Let Windows Installer own the upgrade, feature selection and rollback.
            // Exit immediately so the old executable is unlocked before replacement.
            // Keep the release filename identical for manual, wizard and update installs.
            let folder = self
                .state()?
                .with_extension("msi-cache")
                .join(version.to_string());
            fs::create_dir_all(&folder)?;
            let mut file = tempfile::Builder::new()
                .suffix(".msi")
                .tempfile_in(&folder)?;
            file.write_all(&data)?;
            let installer = folder.join(&name);
            file.persist(&installer).map_err(|e| e.error)?;
            Command::new(crate::windows::system32()?.join("msiexec.exe"))
                .arg("/i")
                .arg(installer)
                .args(["/qn", "/norestart"])
                .spawn()?;
            return Ok(format!(
                "Started the Windows Installer upgrade to {version}."
            ));
        }
        #[cfg(target_os = "macos")]
        if self.install == Install::MacPackage {
            // Installer handles authorization and upgrades the Finder workflow with the CLI.
            let folder = self.state()?.with_extension("pkg-cache");
            fs::create_dir_all(&folder)?;
            let mut file = tempfile::Builder::new()
                .suffix(".pkg")
                .tempfile_in(&folder)?;
            file.write_all(&data)?;
            let installer = folder.join("wspackager.pkg");
            file.persist(&installer).map_err(|e| e.error)?;
            if !Command::new("/usr/bin/open")
                .arg(&installer)
                .status()?
                .success()
            {
                return Err(io::Error::other("Could not open macOS Installer"));
            }
            return Ok(format!(
                "Complete the upgrade to {version} in macOS Installer."
            ));
        }
        self.install(&data)?;
        Ok(format!("Updated wspackager from {VERSION} to {version}."))
    }

    fn enabled(&self, state: &std::path::Path) -> bool {
        #[cfg(windows)]
        if self.install == Install::Msi && !state.with_extension("off").exists() {
            return state.is_file() || crate::windows::automatic();
        }
        state.is_file()
    }

    fn automatic(&self, run: bool) -> io::Result<()> {
        self.managed()?;
        let path = self.state()?;
        if !self.enabled(&path) {
            return Ok(());
        }
        if !path.is_file() {
            fs::create_dir_all(path.parent().unwrap())?;
            File::create_new(&path)?.set_modified(std::time::UNIX_EPOCH)?;
        }
        let state = File::options().read(true).write(true).open(path)?;
        if state.try_lock().is_err() {
            return Ok(());
        }
        if state.metadata()?.modified()?.elapsed().unwrap_or_default() < DAY {
            return Ok(());
        }
        if run {
            state.set_modified(std::time::SystemTime::now())?;
            self.update(true)?;
        } else {
            drop(state);
            let mut worker = Command::new(&self.path);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                worker.creation_flags(0x08000000);
            }
            worker
                .arg("--update-if-due")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
        }
        Ok(())
    }
}

pub fn background() {
    if env::var_os("CI").is_none()
        && let Ok(target) = Target::current()
    {
        let _ = target.automatic(false);
    }
}

pub fn command(args: &[String]) -> Option<io::Result<String>> {
    let action = args.first()?.as_str();
    if !matches!(
        action,
        "--update" | "--check-update" | "--auto-update" | "--update-if-due"
    ) {
        return None;
    }
    if args.iter().any(|arg| arg == "--json") {
        return None;
    }
    Some((|| {
        let target = Target::current()?;
        match (action, &args[1..]) {
            ("--check-update", []) => target.update(false),
            ("--update", []) => target.update(true),
            ("--update-if-due", []) => {
                target.automatic(true)?;
                Ok(String::new())
            }
            ("--auto-update", [setting]) => {
                target.managed()?;
                let state = target.state()?;
                match setting.as_str() {
                    "on" => {
                        fs::create_dir_all(state.parent().unwrap())?;
                        if state.with_extension("off").exists() {
                            fs::remove_file(state.with_extension("off"))?;
                        }
                        File::create(&state)?.set_modified(std::time::UNIX_EPOCH)?;
                    }
                    "off" => {
                        #[cfg(windows)]
                        if target.install == Install::Msi && crate::windows::automatic() {
                            fs::create_dir_all(state.parent().unwrap())?;
                            File::create(state.with_extension("off"))?;
                        }
                        if state.exists() {
                            fs::remove_file(&state)?;
                        }
                    }
                    "status" => {}
                    _ => return Err(io::Error::other("Expected --auto-update on, off or status")),
                }
                Ok(format!(
                    "Automatic updates are {}.",
                    if target.enabled(&state) { "on" } else { "off" }
                ))
            }
            _ => Err(io::Error::other("Invalid update arguments. See --help.")),
        }
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: "test".into(),
                id: 1,
                size: 3,
                digest: Some(format!("sha256:{:x}", Sha256::digest(b"abc"))),
            }],
        }
    }

    #[test]
    fn only_new_stable_releases_with_exact_artifact_are_eligible() {
        for tag in ["v2.9.0", VERSION, "v99.0.0-rc.1"] {
            assert!(select(release(tag), "test").unwrap().is_none());
        }
        let mut draft = release("v99.0.0");
        draft.draft = true;
        assert!(select(draft, "test").unwrap().is_none());
        assert!(select(release("v99.0.0"), "other").is_err());
        let (_, asset) = select(release("v99.0.0"), "test").unwrap().unwrap();
        assert!(verify(&asset, b"abc").is_ok());
        assert!(verify(&asset, b"ab").is_err());
        assert!(verify(&asset, b"xyz").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn replacement_is_atomic_and_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wspackager");
        fs::write(&path, "version one").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o751)).unwrap();
        let target = Target {
            path: path.clone(),
            install: Install::Native,
        };
        let asset = target.asset().unwrap();
        let data = b"version two";
        let metadata = serde_json::json!({
            "tag_name":"v99.0.0", "prerelease":false, "draft":false,
            "assets":[{"name":asset, "id":123, "size":data.len(),
                "digest":format!("sha256:{:x}", Sha256::digest(data))}]
        });
        let fetch = |endpoint: &str, _: &str, _: u64| match endpoint {
            "latest" => Ok(metadata.to_string().into_bytes()),
            "assets/123" => Ok(data.to_vec()),
            _ => panic!("unexpected fetch"),
        };
        assert!(
            target
                .update_with(false, fetch)
                .unwrap()
                .contains("available")
        );
        assert_eq!(fs::read(&path).unwrap(), b"version one");
        assert!(
            target
                .update_with(true, |endpoint, accept, size| {
                    if endpoint == "latest" {
                        fetch(endpoint, accept, size)
                    } else {
                        Ok(b"forged data".to_vec())
                    }
                })
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), b"version one");
        target.update_with(true, fetch).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"version two");
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o751);
    }
}
