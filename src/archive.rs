use crate::{
    Error, Result,
    source::{self, Source, is_link, normalize, open_file},
};
use flate2::{Compression, write::GzEncoder};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, BufWriter, Read, Seek, Write},
    path::{Path, PathBuf},
};
use tar::{Builder, EntryType, Header};
use tempfile::{NamedTempFile, TempDir};

pub enum Content {
    Directory,
    Disk(PathBuf),
    Generated(File),
}

#[derive(Default)]
pub struct Archive(BTreeMap<String, Content>);

impl Archive {
    pub fn add(&mut self, name: &str, data: Content) {
        for (i, _) in name.match_indices('/') {
            self.0
                .entry(name[..=i].to_owned())
                .or_insert(Content::Directory);
        }
        self.0.insert(name.to_owned(), data);
    }

    pub fn files(&self) -> Vec<String> {
        self.0
            .keys()
            .filter(|key| !key.ends_with('/'))
            .cloned()
            .collect()
    }

    /// Walk only the requested payload. Inject style subarchives from anonymous
    /// files so no intermediate archive can overwrite a package input.
    pub fn directory(
        source: &Source,
        root: &str,
        excluded: &HashSet<String>,
        overlays: &mut BTreeMap<String, File>,
    ) -> Result<Self> {
        let mut archive = Self::default();
        let mut pending = vec![String::new()];
        while let Some(parent) = pending.pop() {
            for entry in fs::read_dir(source.root.join(root).join(&parent))? {
                let entry = entry?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|s| source::invalid(&s.to_string_lossy()))?;
                let path = format!("{parent}{name}");
                if name.contains('\\') || normalize(&path)? != path {
                    return Err(source::invalid(&path));
                }
                let relative = format!("{root}/{path}");
                let meta = entry.path().symlink_metadata()?;
                if is_link(&meta) || !(meta.is_dir() || meta.is_file()) {
                    return Err(source::unsupported(&path));
                }
                if excluded.contains(&relative) {
                    continue;
                }
                if meta.is_dir() {
                    let dir = format!("{path}/");
                    archive.add(&dir, Content::Directory);
                    pending.push(dir);
                } else {
                    archive.add(&path, Content::Disk(entry.path()));
                }
            }
        }
        let prefix = format!("{root}/");
        let matches = overlays
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect::<Vec<_>>();
        for key in matches {
            archive.add(
                &key[prefix.len()..],
                Content::Generated(overlays.remove(&key).unwrap()),
            );
        }
        Ok(archive)
    }

    fn append(self, output: impl Write) -> Result<()> {
        let mut tar = Builder::new(output);
        for (path, entry) in self.0 {
            // WSC's GNU LongLink reader consumes a single 512-byte block including the NUL.
            if path.len() > 511 {
                return Err(source::invalid(&path));
            }
            let mut header = Header::new_gnu();
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(0);
            let mut file = match entry {
                Content::Directory => {
                    header.set_entry_type(EntryType::Directory);
                    header.set_mode(0o755);
                    header.set_size(0);
                    tar.append_data(&mut header, path, io::empty())?;
                    continue;
                }
                Content::Disk(path) => open_file(&path)?,
                Content::Generated(file) => file,
            };
            let meta = file.metadata()?;
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let executable = false;
            header.set_mode(if executable { 0o755 } else { 0o644 });
            header.set_entry_type(EntryType::Regular);
            header.set_size(meta.len());
            let mut data = (&mut file).take(meta.len());
            tar.append_data(&mut header, &path, &mut data)?;
            if data.limit() != 0 || file.metadata()?.len() != meta.len() {
                return Err(Error::file(
                    "SOURCE_CHANGED",
                    format!("File changed while packaging '{path}'."),
                    serde_json::json!({"path": path}),
                ));
            }
        }
        tar.finish()?;
        Ok(())
    }

    fn write(self, name: &str, output: &File) -> Result<()> {
        let mut writer = BufWriter::with_capacity(128 * 1024, output);
        if name.to_ascii_lowercase().ends_with(".tar") {
            self.append(&mut writer)?;
        } else {
            let mut encoder = GzEncoder::new(&mut writer, Compression::default());
            self.append(&mut encoder)?;
            encoder.finish()?;
        }
        writer.flush()?;
        Ok(())
    }

    pub fn nested(self, name: &str) -> Result<File> {
        let mut file = tempfile::tempfile()?;
        self.write(name, &file)?;
        file.rewind()?;
        Ok(file)
    }

    pub fn publish(self, destination: &Path, stale: &[PathBuf]) -> Result<u64> {
        let parent = destination
            .parent()
            .ok_or_else(|| source::invalid(&destination.to_string_lossy()))?;
        fs::create_dir_all(parent)?;
        let previous = match destination.symlink_metadata() {
            Ok(meta) if !meta.is_file() || is_link(&meta) => {
                return Err(source::unsupported(&destination.to_string_lossy()));
            }
            Ok(meta) => Some(meta),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        let mut builder = tempfile::Builder::new();
        builder.prefix(".wspackager-");
        // Preserve the previous file's restrictions throughout staging. For a new
        // destination, let the process umask limit the usual creation mode.
        #[cfg(unix)]
        if previous.is_none() {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o666));
        }
        let output = builder.tempfile_in(parent)?;
        self.write(&destination.to_string_lossy(), output.as_file())?;
        let size = output.as_file().metadata()?.len();
        if let Some(meta) = previous {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                output
                    .as_file()
                    .set_permissions(fs::Permissions::from_mode(
                        meta.permissions().mode() & 0o777,
                    ))?;
            }
            #[cfg(windows)]
            if meta.permissions().readonly() {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied).into());
            }
        }
        commit(stale, || persist(output, destination))?;
        Ok(size)
    }
}

fn persist(output: NamedTempFile, destination: &Path) -> io::Result<()> {
    output.persist(destination).map(|_| ()).map_err(|e| e.error)
}

// v2 consumes stale style archives on success. Keep each original on the
// same filesystem until the final atomic rename succeeds, including child packages.
fn commit(stale: &[PathBuf], publish: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let mut backups: Vec<(&Path, TempDir)> = Vec::new();
    let result = (|| {
        for path in stale {
            let meta = path.symlink_metadata()?;
            if !meta.is_file() || is_link(&meta) {
                return Err(io::Error::other("Style archive is not a regular file"));
            }
            let dir = tempfile::Builder::new()
                .prefix(".wspackager-")
                .tempdir_in(path.parent().unwrap())?;
            fs::rename(path, dir.path().join("original"))?;
            backups.push((path, dir));
        }
        publish()
    })();
    let mut failure = None;
    for (path, dir) in backups.into_iter().rev() {
        if result.is_err()
            && let Err(err) = fs::rename(dir.path().join("original"), path)
        {
            let backup = dir.keep();
            failure = Some(io::Error::other(format!(
                "Failed to restore {}: {err}. Backup retained at {}",
                path.display(),
                backup.display()
            )));
            continue;
        }
        if let Err(err) = dir.close() {
            failure = Some(err);
        }
    }
    if let Some(err) = failure {
        return Err(err);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_commit_restores_parent_and_child() {
        let dir = tempfile::tempdir().unwrap();
        let paths = [
            dir.path().join("style.tar"),
            dir.path().join("child/style.tgz"),
        ];
        fs::create_dir(dir.path().join("child")).unwrap();
        for path in &paths {
            fs::write(path, b"old").unwrap();
        }
        let error = commit(&paths, || {
            assert!(paths.iter().all(|p| !p.exists()));
            Err(io::ErrorKind::PermissionDenied.into())
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        for path in paths {
            assert_eq!(fs::read(path).unwrap(), b"old");
        }
    }

    #[test]
    fn failed_child_staging_restores_earlier_moves() {
        let dir = tempfile::tempdir().unwrap();
        let style = dir.path().join("style.tar");
        fs::write(&style, b"old").unwrap();
        let paths = [style.clone(), dir.path().join("missing.tar")];
        assert!(commit(&paths, || panic!("must not publish")).is_err());
        assert_eq!(fs::read(style).unwrap(), b"old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
