//! Notification activations can originate outside wspackager. A URI can only
//! name a short-lived record created for the current user, never a file path.
use ::windows::core::GUID;
use std::{
    env,
    fs::{self, File, Metadata},
    io::{self, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};

pub const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
pub const LOG: Store = Store {
    folder: "logs",
    extension: "log",
    scheme: "wspackager-log:",
};
pub const ARCHIVE: Store = Store {
    folder: "notifications",
    extension: "path",
    scheme: "wspackager-show:",
};

pub struct Store {
    folder: &'static str,
    extension: &'static str,
    scheme: &'static str,
}

fn regular(meta: &Metadata) -> bool {
    // Includes both symlinks and junctions.
    meta.file_attributes() & 0x400 == 0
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

impl Store {
    fn directory(&self) -> io::Result<PathBuf> {
        let mut path = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| io::Error::other("Missing LOCALAPPDATA"))?;
        for name in ["wspackager", self.folder] {
            path.push(name);
            match path.symlink_metadata() {
                Ok(meta) if !meta.is_dir() || !regular(&meta) => {
                    return Err(io::Error::other("Invalid notification directory"));
                }
                Ok(_) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err),
            }
        }
        Ok(path)
    }

    fn cleanup(&self, root: &Path) {
        let Ok(items) = fs::read_dir(root) else {
            return;
        };
        for item in items.flatten() {
            let path = item.path();
            if path.extension().is_some_and(|ext| ext == self.extension)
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

    pub fn save(&self, content: &str) -> io::Result<String> {
        self.save_in(&self.directory()?, content)
    }

    fn save_in(&self, root: &Path, content: &str) -> io::Result<String> {
        fs::create_dir_all(root)?;
        let id = format!("{:032x}", GUID::new().map_err(io::Error::other)?.to_u128());
        let path = root.join(format!("{id}.{}", self.extension));
        let mut file = File::create_new(&path)?;
        file.write_all(content.as_bytes())?;
        file.flush()?;
        Ok(format!("{}{id}", self.scheme))
    }

    pub fn resolve(&self, uri: &str) -> io::Result<PathBuf> {
        self.resolve_in(&self.directory()?, uri)
    }

    fn resolve_in(&self, root: &Path, uri: &str) -> io::Result<PathBuf> {
        let id = uri
            .strip_prefix(self.scheme)
            .filter(|s| valid(s))
            .ok_or_else(|| io::Error::other("Invalid notification ID"))?;
        let path = root.join(format!("{id}.{}", self.extension));
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || !regular(&meta) || expired(&meta) {
            return Err(io::Error::other("The notification is no longer available"));
        }
        Ok(path)
    }
}

pub fn cleanup() {
    for store in [LOG, ARCHIVE] {
        if let Ok(root) = store.directory() {
            store.cleanup(&root);
        }
    }
}

fn archive_path(record: &Path) -> io::Result<PathBuf> {
    let path = PathBuf::from(fs::read_to_string(record)?);
    if !path.is_absolute()
        || !path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| wspackager::archive_stem(name).is_some())
    {
        return Err(io::Error::other("Invalid package path"));
    }
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || !regular(&meta) {
        return Err(io::Error::other("The package is no longer available"));
    }
    Ok(path)
}

pub fn show(uri: &str) -> io::Result<String> {
    let path = archive_path(&ARCHIVE.resolve(uri)?)?;
    super::explorer::reveal(&path).map_err(io::Error::other)?;
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn only_our_unexpired_records_can_be_opened_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for store in [LOG, ARCHIVE] {
            let a = store.save_in(root, "first").unwrap();
            let b = store.save_in(root, "second").unwrap();
            assert_ne!(a, b);
            let first = store.resolve_in(root, &a).unwrap();
            assert_eq!(fs::read_to_string(&first).unwrap(), "first");
            for invalid in [
                "../file",
                "file:///test",
                "%2f",
                "abc",
                &format!("{a}?x"),
                &format!("{a}/foo"),
            ] {
                assert!(
                    store
                        .resolve_in(root, &format!("{}{invalid}", store.scheme))
                        .is_err()
                );
            }
            let other = root.join(format!("manual.{}", store.extension));
            for file in [
                File::options().write(true).open(&first).unwrap(),
                File::create(&other).unwrap(),
            ] {
                file.set_modified(SystemTime::now() - LIFETIME - Duration::from_secs(10))
                    .unwrap();
            }
            assert!(store.resolve_in(root, &a).is_err());
            store.cleanup(root);
            assert!(!first.exists());
            assert!(other.exists());
            assert!(store.resolve_in(root, &b).is_ok());
        }
    }

    #[test]
    fn each_success_reveals_its_own_archive_and_never_opens_a_log() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut builds = Vec::new();
        for name in ["first, test & ä.tar.gz", "other.tgz", "third.tar"] {
            let path = root.join(name);
            fs::write(&path, "archive").unwrap();
            builds.push((ARCHIVE.save_in(root, path.to_str().unwrap()).unwrap(), path));
        }
        for (uri, path) in builds {
            assert!(LOG.resolve_in(root, &uri).is_err());
            let record = ARCHIVE.resolve_in(root, &uri).unwrap();
            assert_eq!(archive_path(&record).unwrap(), path);
            fs::remove_file(path).unwrap();
            assert!(archive_path(&record).is_err());
        }
        let other = root.join("other.txt");
        fs::write(&other, "text").unwrap();
        assert!(
            ARCHIVE
                .resolve_in(root, &LOG.save_in(root, "error").unwrap())
                .is_err()
        );
        for path in ["relative.tar", other.to_str().unwrap()] {
            let record = ARCHIVE.save_in(root, path).unwrap();
            assert!(archive_path(&ARCHIVE.resolve_in(root, &record).unwrap()).is_err());
        }
    }
}
