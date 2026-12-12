//! An error toast carries only an opaque ID. Never accept a path or a command
//! from a protocol activation, which may also originate outside wspackager.
use ::windows::core::GUID;
use std::{
    env,
    fs::{self, File, Metadata},
    io::{self, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetSystemTime};
use wspackager::Error;

pub const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
const SCHEME: &str = "wspackager-log:";

fn regular(meta: &Metadata) -> bool {
    // Includes both symlinks and junctions.
    meta.file_attributes() & 0x400 == 0
}

fn directory() -> io::Result<PathBuf> {
    let mut path = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("Missing LOCALAPPDATA"))?;
    for name in ["wspackager", "logs"] {
        path.push(name);
        match path.symlink_metadata() {
            Ok(meta) if !meta.is_dir() || !regular(&meta) => {
                return Err(io::Error::other("Invalid diagnostics directory"));
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(path)
}

fn valid(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

fn expired(meta: &Metadata) -> bool {
    meta.modified()
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_none_or(|age| age >= LIFETIME)
}

fn cleanup(root: &Path) {
    let Ok(items) = fs::read_dir(root) else {
        return;
    };
    for item in items.flatten() {
        let path = item.path();
        if path.extension().is_some_and(|ext| ext == "log")
            && path.file_stem().and_then(|s| s.to_str()).is_some_and(valid)
            && let Ok(meta) = path.symlink_metadata()
            && meta.is_file()
            && regular(&meta)
            && expired(&meta)
        {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn prepare() -> io::Result<PathBuf> {
    let dir = directory()?;
    cleanup(&dir);
    Ok(dir)
}

fn timestamp() -> String {
    let mut now = SYSTEMTIME::default();
    // SAFETY: GetSystemTime initializes the supplied writable SYSTEMTIME.
    unsafe { GetSystemTime(&mut now) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

pub fn write(root: &Path, source: &Path, error: &Error) -> io::Result<String> {
    fs::create_dir_all(root)?;
    let id = format!("{:032x}", GUID::new().map_err(io::Error::other)?.to_u128());
    let path = root.join(format!("{id}.log"));
    let mut file = File::create_new(&path)?;
    let report = format!(
        "WoltLab Suite Packager {} ({})\n{}\n\nSource folder\n{}\n\n{} [{}]\n{}\n",
        crate::VERSION,
        env::consts::ARCH,
        timestamp(),
        source.display(),
        error.name,
        error.code.as_deref().unwrap_or("UNKNOWN"),
        error.message
    );
    file.write_all(report.as_bytes())?;
    if !error.meta.is_null() {
        writeln!(file, "\nDetails\n{:#}", error.meta)?;
    }
    file.flush()?;
    Ok(format!("{SCHEME}{id}"))
}

fn resolve(root: &Path, uri: &str) -> io::Result<PathBuf> {
    let id = uri
        .strip_prefix(SCHEME)
        .filter(|s| valid(s))
        .ok_or_else(|| io::Error::other("Invalid log ID"))?;
    let path = root.join(format!("{id}.log"));
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || !regular(&meta) || expired(&meta) {
        return Err(io::Error::other("The build log is no longer available"));
    }
    Ok(path)
}

pub fn open(uri: &str) -> io::Result<String> {
    let path = resolve(&prepare()?, uri)?;
    Command::new(super::system32()?.join("notepad.exe"))
        .arg(path)
        // Explorer launches a detached process. Notepad must not inherit invalid
        // console handles or hold open the caller's redirected streams.
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn only_our_unexpired_logs_can_be_opened_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let err = Error::from(io::Error::other("one\ntwo"));
        let a = write(root, Path::new("One & Two"), &err).unwrap();
        let b = write(root, Path::new("Other"), &err).unwrap();
        assert_ne!(a, b);
        let first = resolve(root, &a).unwrap();
        let text = fs::read_to_string(&first).unwrap();
        assert!(text.contains("One & Two") && text.contains("one\ntwo"));
        for invalid in [
            "wspackager-log:../file",
            "file:///test",
            "wspackager-log:%2f",
            "wspackager-log:abc",
            &format!("{a}?x"),
            &format!("{a}/foo"),
        ] {
            assert!(resolve(root, invalid).is_err());
        }
        let other = root.join("manual.log");
        for file in [
            File::options().write(true).open(&first).unwrap(),
            File::create(&other).unwrap(),
        ] {
            file.set_modified(SystemTime::now() - LIFETIME - Duration::from_secs(10))
                .unwrap();
        }
        assert!(resolve(root, &a).is_err());
        cleanup(root);
        assert!(!first.exists());
        assert!(other.exists());
        assert!(resolve(root, &b).is_ok());
    }
}
