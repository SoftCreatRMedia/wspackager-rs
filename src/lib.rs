//! Build WoltLab Suite archives without changing the process working directory.
//!
//! ```no_run
//! let options = wspackager::Options::default();
//! let package = wspackager::run(&options)?;
//! println!("{}", package.result.path.display());
//! # Ok::<(), wspackager::Error>(())
//! ```
mod archive;
mod manifest;
mod package;
mod source;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fmt, io,
    path::{Path, PathBuf},
};

/// Relative paths are resolved against the caller's current directory.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct Options {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub pips: BTreeMap<String, String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            source: ".".into(),
            destination: ".".into(),
            pips: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RunResult {
    pub filename: String,
    pub path: PathBuf,
    pub filesize: String,
}

#[derive(Debug)]
pub struct Build {
    pub result: RunResult,
    /// File entries in the outer package, for displaying the package tree.
    pub entries: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Error {
    pub name: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub meta: Value,
}

impl Error {
    fn new(
        name: &'static str,
        code: impl Into<String>,
        message: impl Into<String>,
        meta: Value,
    ) -> Self {
        Self {
            name,
            message: message.into(),
            code: Some(code.into()),
            meta,
        }
    }

    fn file(code: &str, message: impl Into<String>, meta: Value) -> Self {
        Self::new("FileAccessError", code, message, meta)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        let code = match err.kind() {
            io::ErrorKind::NotFound => "ENOENT",
            io::ErrorKind::PermissionDenied => "EACCES",
            io::ErrorKind::AlreadyExists => "EEXIST",
            io::ErrorKind::NotADirectory => "ENOTDIR",
            io::ErrorKind::IsADirectory => "EISDIR",
            io::ErrorKind::StorageFull => "ENOSPC",
            _ => "EIO",
        };
        Self::new("Error", code, err.to_string(), Value::Null)
    }
}

type Result<T> = std::result::Result<T, Error>;

/// Resolve CLI paths lexically, without requiring the destination to exist.
pub fn absolute(path: &Path) -> io::Result<PathBuf> {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    let mut result = PathBuf::new();
    for component in std::path::absolute(path)?.components() {
        match component {
            std::path::Component::ParentDir => {
                result.pop();
            }
            std::path::Component::CurDir => {}
            _ => result.push(component),
        }
    }
    Ok(result)
}

/// Resolve the manifest and write one complete package, atomically replacing the destination.
pub fn run(options: &Options) -> Result<Build> {
    package::build(
        &absolute(&options.source)?,
        &absolute(&options.destination)?,
        &options.pips,
    )
}

pub fn archive_stem(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    [".tar.gz", ".tgz", ".tar"]
        .iter()
        .find_map(|suffix| lower.strip_suffix(suffix).map(|s| &name[..s.len()]))
}
