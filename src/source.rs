use crate::{Error, Result};
use ferralk_glob::{Pattern, PatternOptions};
use serde_json::json;
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsString,
    fs::{self, File, Metadata},
    path::{Path, PathBuf},
};

pub fn has_magic(path: &str) -> bool {
    Pattern::has_wildcards(path, PatternOptions::default().braces(true).extglob(true))
}

pub fn invalid(path: &str) -> Error {
    Error::file(
        "SOURCE_PATH_INVALID",
        format!("Invalid source path '{path}': expected a path inside the package source."),
        json!({"path": path}),
    )
}

pub fn normalize(path: &str) -> Result<String> {
    let relative = path.replace('\\', "/");
    if relative.starts_with('/')
        || relative.contains(':')
        || relative.bytes().any(|b| b.is_ascii_control())
    {
        return Err(invalid(path));
    }
    let mut parts = Vec::new();
    for part in relative.split('/') {
        match part {
            "" | "." => continue,
            ".." => return Err(invalid(path)),
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err(invalid(path));
    }
    Ok(parts.join("/"))
}

pub fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject junctions and other reparse points as well as symlinks.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

pub fn open_file(path: &Path) -> Result<File> {
    let mut opts = File::options();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = opts
        .open(path)
        .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    let meta = file.metadata()?;
    if !meta.is_file() || is_link(&meta) {
        return Err(unsupported(&path.to_string_lossy()));
    }
    Ok(file)
}

pub fn unsupported(path: &str) -> Error {
    Error::file(
        "SOURCE_FILE_TYPE_INVALID",
        format!("Unsupported file type in package source: '{path}'."),
        json!({"path": path}),
    )
}

pub struct Source {
    pub root: PathBuf,
    names: RefCell<HashMap<PathBuf, HashSet<OsString>>>,
}

impl Source {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            names: RefCell::default(),
        }
    }

    // Only cache directory listings. No generated archive is written to the source during traversal.
    pub fn stat(&self, relative: &str) -> Result<Option<Metadata>> {
        let mut path = self.root.clone();
        let mut result = None;
        for part in normalize(relative)?.split('/') {
            let mut names = self.names.borrow_mut();
            if !names.contains_key(&path) {
                let entries = match fs::read_dir(&path) {
                    Ok(entries) => entries,
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                        ) =>
                    {
                        return Ok(None);
                    }
                    Err(e) => return Err(e.into()),
                };
                names.insert(
                    path.clone(),
                    entries
                        .map(|e| e.map(|e| e.file_name()))
                        .collect::<std::io::Result<_>>()?,
                );
            }
            if !names[&path].contains(std::ffi::OsStr::new(part)) {
                return Ok(None);
            }
            path.push(part);
            let meta = path.symlink_metadata()?;
            if is_link(&meta) {
                return Err(Error::file(
                    "SOURCE_SYMLINK",
                    format!("Symbolic links are not allowed in package sources: '{relative}'."),
                    json!({"path": relative}),
                ));
            }
            result = Some(meta);
        }
        Ok(result)
    }

    /// Expand and validate *all* brace variants before opening any candidate directory.
    pub fn matches(&self, pattern: &str) -> Result<BTreeSet<String>> {
        let limit = (16 * 1024 * 1024 / pattern.len().max(1)).min(100_000);
        let patterns = brace_expansion::expand_with_max(pattern, limit + 1);
        if patterns.len() > limit {
            return Err(invalid(pattern));
        }
        let patterns = patterns
            .iter()
            .map(|p| normalize(p))
            .collect::<Result<Vec<_>>>()?;
        let mut results = BTreeSet::new();
        for expanded in patterns {
            let parts: Vec<_> = expanded.split('/').collect();
            let options = PatternOptions::default().extglob(true);
            let matchers = parts
                .iter()
                .map(|part| Pattern::compile(part, options).map_err(|_| invalid(pattern)))
                .collect::<Result<Vec<_>>>()?;
            let mut pending = vec![(String::new(), 0)];
            let mut visited = HashSet::new();
            while let Some((parent, i)) = pending.pop() {
                if !visited.insert((parent.clone(), i)) {
                    continue;
                }
                let recursive = parts[i] == "**";
                let last = i + 1 == parts.len();
                if recursive && !last {
                    pending.push((parent.clone(), i + 1));
                }
                for entry in fs::read_dir(self.root.join(&parent))? {
                    let entry = entry?;
                    let Ok(name) = entry.file_name().into_string() else {
                        continue;
                    };
                    if !matchers[i].is_match(&name) {
                        continue;
                    }
                    let file = if parent.is_empty() {
                        name.clone()
                    } else {
                        format!("{parent}/{name}")
                    };
                    if name.contains('\\') || normalize(&file)? != file {
                        return Err(invalid(&file));
                    }
                    let meta = entry.path().symlink_metadata()?;
                    if is_link(&meta) {
                        if last || !recursive {
                            self.stat(&file)?;
                        }
                        continue;
                    }
                    if meta.is_dir() {
                        if recursive || !last {
                            pending.push((file, if recursive { i } else { i + 1 }));
                        }
                    } else if last {
                        results.insert(file);
                    }
                }
            }
        }
        Ok(results)
    }
}
