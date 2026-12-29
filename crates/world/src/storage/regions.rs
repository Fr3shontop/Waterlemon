//! All region files of a directory.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;

use tracing::{debug, error, warn};
use waterlemon_common::ChunkPos;
use waterlemon_nbt::{Compound, ReadError, read_file, write_file};

use super::anvil::ChunkError;
use super::region::{self, Region, RegionError, RegionPos};
use super::{Unusable, files};

/// Open files per thread.
const MAX_OPEN: usize = 64;
/// The memory that the values of a chunk may take. Chests full of books can
/// make chunks large.
pub(super) const MAX_CHUNK_MEMORY: usize = 256 * 1024 * 1024;

pub(super) struct Regions {
    dir: PathBuf,
    /// What the files contain, for the log
    content: &'static str,
    open: HashMap<RegionPos, Region>,
    /// Regions in which something gets lost when a chunk is saved, and whether
    /// there is a copy already.
    lossy: HashMap<RegionPos, bool>,
    /// Regions with unusable chunks that are already in the log.
    reported: HashSet<RegionPos>,
}

/// Why a saved chunk cannot be used.
enum Failure {
    /// Its content is lost and it can be replaced.
    Damaged(String),
    /// Its content may still be fine, so it must not be replaced.
    Unusable(String),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Unusable(error.to_string())
    }
}

impl From<RegionError> for Failure {
    fn from(error: RegionError) -> Self {
        match error {
            RegionError::Io(_) | RegionError::UnsupportedCompression(_) | RegionError::TooLarge => {
                Self::Unusable(error.to_string())
            }
            RegionError::InvalidLocation
            | RegionError::InvalidLength
            | RegionError::UnknownCompression(_)
            | RegionError::InvalidData(_)
            | RegionError::MissingFile(_) => Self::Damaged(error.to_string()),
        }
    }
}

impl From<ReadError> for Failure {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::TooLarge { .. } => Self::Unusable(error.to_string()),
            _ => Self::Damaged(error.to_string()),
        }
    }
}

impl From<ChunkError> for Failure {
    fn from(error: ChunkError) -> Self {
        match error {
            ChunkError::Version(_) => Self::Unusable(error.to_string()),
            _ => Self::Damaged(error.to_string()),
        }
    }
}

impl Regions {
    pub fn new(dir: PathBuf, content: &'static str) -> Self {
        Self {
            dir,
            content,
            open: HashMap::new(),
            lossy: HashMap::new(),
            reported: HashSet::new(),
        }
    }

    /// Returns the content of a chunk, or `None` if it does not exist or is
    /// damaged.
    pub fn load<T>(
        &mut self,
        pos: ChunkPos,
        decode: impl FnOnce(Compound) -> Result<T, ChunkError>,
    ) -> Result<Option<T>, Unusable> {
        let content = self.content;
        let result = self
            .read(pos)
            .and_then(|nbt| Ok(nbt.map(decode).transpose()?));
        match result {
            Ok(content) => Ok(content),
            Err(Failure::Damaged(reason)) => {
                error!(chunk = ?pos, content, reason, "a chunk is damaged and gets replaced");
                self.will_lose_something(pos);
                Ok(None)
            }
            Err(Failure::Unusable(reason)) => {
                let region = RegionPos::from(pos);
                // There may be thousands, e.g. in a world of another version.
                if self.reported.insert(region) {
                    let region = region.path(&self.dir);
                    error!(
                        region = %region.display(), chunk = ?pos, content, reason,
                        "chunks cannot be loaded, showing only the first one of this region"
                    );
                } else {
                    debug!(chunk = ?pos, content, reason, "a chunk cannot be loaded");
                }
                Err(Unusable)
            }
        }
    }

    /// Makes sure that there is a copy of the region before a chunk in it is
    /// replaced.
    pub fn will_lose_something(&mut self, pos: ChunkPos) {
        self.lossy.entry(pos.into()).or_insert(false);
    }

    /// Returns `None` if the chunk does not exist yet.
    fn read(&mut self, pos: ChunkPos) -> Result<Option<Compound>, Failure> {
        let region = RegionPos::from(pos);
        if !self.open.contains_key(&region) && !region.path(&self.dir).try_exists()? {
            return Ok(None);
        }
        let Some(data) = self.open(region)?.read(pos)? else {
            return Ok(None);
        };
        Ok(Some(read_file(&mut &data[..], MAX_CHUNK_MEMORY)?))
    }

    fn open(&mut self, pos: RegionPos) -> io::Result<&mut Region> {
        if !self.open.contains_key(&pos) {
            let region = Region::open(&self.dir, pos)?;
            if region.is_list_lost() && !self.lossy.contains_key(&pos) {
                let path = pos.path(&self.dir);
                error!(region = %path.display(), "the list of the saved chunks is lost");
                self.lossy.insert(pos, false);
            }
            if self.open.len() >= MAX_OPEN
                && let Some(other) = self.open.keys().next().copied()
            {
                self.open.remove(&other);
            }
            self.open.insert(pos, region);
        }
        self.open
            .get_mut(&pos)
            .ok_or_else(|| io::Error::other("the region was just opened"))
    }

    /// Writes chunks, which all have to be in the region, and removes those
    /// without content. Returns those that are on the disk now.
    pub fn save(
        &mut self,
        region: RegionPos,
        chunks: impl Iterator<Item = (ChunkPos, Option<Compound>)>,
    ) -> Vec<ChunkPos> {
        self.write(region, chunks).unwrap_or_else(|error| {
            let path = region.path(&self.dir);
            error!(region = %path.display(), %error, "chunks were not saved, trying again later");
            // The state of the file is not known.
            self.open.remove(&region);
            Vec::new()
        })
    }

    fn write(
        &mut self,
        region: RegionPos,
        chunks: impl Iterator<Item = (ChunkPos, Option<Compound>)>,
    ) -> io::Result<Vec<ChunkPos>> {
        // Notices whether the region is lossy.
        self.open(region)?;
        self.keep_copy(region)?;
        let mut saved = Vec::new();
        for (pos, content) in chunks {
            let Some(content) = content else {
                saved.push((pos, None));
                continue;
            };
            let mut data = Vec::new();
            match write_file(&content, &mut data) {
                Ok(()) => saved.push((pos, Some(region::compress(&data)?))),
                Err(error) => error!(chunk = ?pos, %error, "a chunk cannot be saved"),
            }
        }
        self.open(region)?.write(&saved)?;
        Ok(saved.into_iter().map(|(pos, _)| pos).collect())
    }

    /// Copies a lossy region before the first chunk in it is replaced.
    fn keep_copy(&mut self, region: RegionPos) -> io::Result<()> {
        if self.lossy.get(&region) != Some(&false) {
            return Ok(());
        }
        let copy = files::keep_damaged(&region.path(&self.dir))?;
        warn!(copy = %copy.display(), "kept a copy of a damaged region file");
        self.lossy.insert(region, true);
        Ok(())
    }
}

/// The regions of some chunks.
pub(super) fn all<'a>(chunks: impl Iterator<Item = &'a ChunkPos>) -> HashSet<RegionPos> {
    chunks.map(|pos| RegionPos::from(*pos)).collect()
}
