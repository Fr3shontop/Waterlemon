//! The files of the players, which have the same names and content as in vanilla.

use std::io;
use std::path::{Path, PathBuf};

use tracing::{error, warn};
use uuid::Uuid;
use waterlemon_common::files;
use waterlemon_nbt::Compound;

use super::level::{StorageError, check_version, compress, read_newest};

pub(super) fn directory(world: &Path) -> PathBuf {
    world.join("players/data")
}

fn path(dir: &Path, id: Uuid) -> PathBuf {
    dir.join(format!("{id}.dat"))
}

/// Returns `None` for a new player. A damaged file is copied and then replaced
/// by the one before it.
pub(super) fn load(dir: &Path, id: Uuid) -> Result<Option<Compound>, StorageError> {
    let path = path(dir, id);
    match read_newest(&path) {
        Ok(Some((data, damage))) => {
            if damage.is_some() {
                keep_damaged(&path)?;
            }
            check_version(&path, &data)?;
            Ok(Some(data))
        }
        Ok(None) => Ok(None),
        Err(StorageError::Damaged { path, reason }) => {
            error!(file = %path.display(), reason, "the data of a player is lost");
            keep_damaged(&path)?;
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn keep_damaged(path: &Path) -> Result<(), StorageError> {
    let copy = files::keep_damaged(path).map_err(StorageError::io(path))?;
    warn!(copy = %copy.display(), "kept a copy of a damaged player file");
    Ok(())
}

pub(super) fn save(dir: &Path, id: Uuid, data: &Compound) -> io::Result<()> {
    files::replace_and_keep_old(&path(dir, id), &compress(data))
}
