//! Changing files without a moment at which their content could get lost.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Replaces the content of a file. An interruption at any moment leaves either
/// the old or the new content.
pub fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    write_synced(&new(path), content)?;
    fs::rename(new(path), path)?;
    sync_directory(path.parent().unwrap_or(path))
}

/// Like [`replace`], but keeps the old content in a second file. After an
/// interruption, the new content may still be in the file [`new`].
pub fn replace_and_keep_old(path: &Path, content: &[u8]) -> io::Result<()> {
    write_synced(&new(path), content)?;
    if path.exists() {
        fs::rename(path, old(path))?;
    }
    fs::rename(new(path), path)?;
    sync_directory(path.parent().unwrap_or(path))
}

/// Copies a file before its damaged content is replaced. Returns the name of
/// the copy.
pub fn keep_damaged(path: &Path) -> io::Result<PathBuf> {
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
    let time = since_1970.map_or(0, |time| time.as_secs());
    let copy = path.with_added_extension(format!("damaged-{time}"));
    fs::copy(path, &copy)?;
    File::options().write(true).open(&copy)?.sync_all()?;
    sync_directory(path.parent().unwrap_or(path))?;
    Ok(copy)
}

/// The name of the file that new content is written to at first.
pub fn new(path: &Path) -> PathBuf {
    with_suffix(path, "_new")
}

/// The name of the file with the old content.
pub fn old(path: &Path) -> PathBuf {
    with_suffix(path, "_old")
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn write_synced(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(content)?;
    file.sync_all()
}

/// Makes sure that new names in the directory survive a power failure.
pub fn sync_directory(dir: &Path) -> io::Result<()> {
    // Windows neither needs this nor allows to open a directory like a file.
    if cfg!(unix) {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}
