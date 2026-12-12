use sha2::{Digest, Sha256};
use std::{
    env, io,
    path::{Path, PathBuf},
};

/// The wizard and CLI must use the same per-executable preferences.
pub fn state_path(path: &Path) -> io::Result<PathBuf> {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }
    .filter(|p| p.is_absolute())
    .ok_or_else(|| io::Error::other("No user configuration directory"))?;
    let key = Sha256::digest(path.as_os_str().as_encoded_bytes());
    Ok(base.join("wspackager/updates").join(format!("{key:x}")))
}
