//! Region files: up to 32 × 32 chunks in one `.mca` file.
//!
//! The file consists of sectors with 4096 bytes. The first one contains the
//! position and the size of every chunk, the second one the times of their last
//! changes. Chunks start at the beginning of a sector.
//!
//! New data never replaces the old data in its place. The first sector points to
//! the old data until the new one is on the disk, so an interruption at any
//! moment leaves either the old or the new version of every chunk.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::{GzDecoder, ZlibDecoder, ZlibEncoder};
use waterlemon_common::ChunkPos;

use super::files;

const SECTOR: usize = 4096;
const CHUNKS: usize = 1024;
/// The sectors before the first chunk.
const HEADER_SECTORS: usize = 2;
/// Larger chunks are in a file of their own.
const MAX_SECTORS: usize = 255;
/// Length and compression type.
const CHUNK_HEADER: usize = 5;
/// This bit of the compression type marks chunks with a file of their own.
const EXTERNAL: u8 = 128;
const GZIP: u8 = 1;
const ZLIB: u8 = 2;
const UNCOMPRESSED: u8 = 3;
/// Optional in vanilla.
const LZ4: u8 = 4;
/// Followed by the name of an algorithm that vanilla does not know.
const CUSTOM: u8 = 127;
/// Protects against damaged data that decompresses to an enormous size.
const MAX_CHUNK_SIZE: usize = 64 * 1024 * 1024;

/// The position of a region, in units of 32 chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct RegionPos {
    pub x: i32,
    pub z: i32,
}

impl From<ChunkPos> for RegionPos {
    fn from(chunk: ChunkPos) -> Self {
        Self {
            x: chunk.x >> 5,
            z: chunk.z >> 5,
        }
    }
}

impl RegionPos {
    pub fn path(self, dir: &Path) -> PathBuf {
        dir.join(format!("r.{}.{}.mca", self.x, self.z))
    }
}

/// Why the data of a chunk cannot be read.
#[derive(Debug, thiserror::Error)]
pub(super) enum RegionError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the compression {0} is not supported")]
    UnsupportedCompression(&'static str),
    #[error("the region file points to data outside of the file")]
    InvalidLocation,
    #[error("the data has an invalid length")]
    InvalidLength,
    #[error("unknown compression type {0}")]
    UnknownCompression(u8),
    #[error("the compressed data is damaged: {0}")]
    InvalidData(io::Error),
    #[error("the data is larger than {MAX_CHUNK_SIZE} bytes")]
    TooLarge,
    #[error("the file {0} is missing")]
    MissingFile(String),
}

pub(super) struct Region {
    dir: PathBuf,
    file: File,
    /// The first sector of every chunk times 256 plus the number of sectors.
    locations: Box<[u32; CHUNKS]>,
    /// In seconds since 1970.
    times: Box<[u32; CHUNKS]>,
    /// How many chunks use each sector. More than one only in damaged files.
    used: Vec<u16>,
}

impl Region {
    /// Opens the file or creates an empty one.
    pub fn open(dir: &Path, pos: RegionPos) -> io::Result<Self> {
        let path = pos.path(dir);
        let is_new = !path.exists();
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        if is_new {
            files::sync_directory(dir)?;
        }
        let mut header = Vec::with_capacity(HEADER_SECTORS * SECTOR);
        (&mut file)
            .take((HEADER_SECTORS * SECTOR) as u64)
            .read_to_end(&mut header)?;
        // A shorter file has no chunks.
        header.resize(HEADER_SECTORS * SECTOR, 0);
        let (numbers, _) = header.as_chunks();
        let mut numbers = numbers.iter().map(|bytes| u32::from_be_bytes(*bytes));
        let mut table = || Box::new(std::array::from_fn(|_| numbers.next().unwrap_or(0)));

        let sectors = usize::try_from(file.metadata()?.len())
            .unwrap_or(usize::MAX)
            .div_ceil(SECTOR);
        let mut region = Self {
            dir: dir.to_owned(),
            file,
            locations: table(),
            times: table(),
            used: vec![0; sectors.max(HEADER_SECTORS)],
        };
        region.used[..HEADER_SECTORS].fill(1);
        for location in *region.locations {
            region.add_user(location);
        }
        Ok(region)
    }

    /// Whether the file has data, but the list of the chunks in it is gone.
    pub fn is_list_lost(&self) -> bool {
        self.used.len() > HEADER_SECTORS && self.locations.iter().all(|location| *location == 0)
    }

    /// Returns the decompressed data, or `None` if the chunk does not exist.
    pub fn read(&mut self, chunk: ChunkPos) -> Result<Option<Vec<u8>>, RegionError> {
        let location = self.locations[index(chunk)];
        if location == 0 {
            return Ok(None);
        }
        let (start, count) = sectors(location).ok_or(RegionError::InvalidLocation)?;
        let mut data = Vec::with_capacity(count * SECTOR);
        self.file.seek(SeekFrom::Start((start * SECTOR) as u64))?;
        (&mut self.file)
            .take((count * SECTOR) as u64)
            .read_to_end(&mut data)?;
        let Some((header, data)) = data.split_first_chunk::<CHUNK_HEADER>() else {
            return Err(RegionError::InvalidLocation);
        };
        let [length @ .., compression] = *header;
        let length = u32::from_be_bytes(length) as usize;
        let data = length
            .checked_sub(1)
            .and_then(|length| data.get(..length))
            .ok_or(RegionError::InvalidLength)?;
        if compression & EXTERNAL == 0 {
            decompress(compression, data).map(Some)
        } else {
            let path = self.external_file(chunk);
            let data = std::fs::read(&path).map_err(|error| match error.kind() {
                ErrorKind::NotFound => RegionError::MissingFile(path.display().to_string()),
                _ => error.into(),
            })?;
            decompress(compression & !EXTERNAL, &data).map(Some)
        }
    }

    /// Saves the chunks, whose data was returned by [`compress`], and removes
    /// those without data. They have to be in this region.
    ///
    /// After an error, the file still has the old or the new data of all chunks
    /// and has to be opened again.
    pub fn write(&mut self, chunks: &[(ChunkPos, Option<Vec<u8>>)]) -> io::Result<()> {
        let mut locations = self.locations.clone();
        let mut times = self.times.clone();
        self.write_data(chunks, &mut locations)?;
        for (chunk, _) in chunks {
            times[index(*chunk)] = now();
        }
        self.write_header(&locations, &times)?;
        let old = std::mem::replace(&mut self.locations, locations);
        self.times = times;
        for (chunk, _) in chunks {
            self.remove_user(old[index(*chunk)]);
        }
        for (chunk, data) in chunks {
            if !data.as_ref().is_some_and(|data| is_external(data.len())) {
                // Usually it does not exist. A forgotten one does no harm.
                let _ = std::fs::remove_file(self.external_file(*chunk));
            }
        }
        Ok(())
    }

    /// Writes everything except for the header and waits for the disk.
    fn write_data(
        &mut self,
        chunks: &[(ChunkPos, Option<Vec<u8>>)],
        locations: &mut [u32; CHUNKS],
    ) -> io::Result<()> {
        for (chunk, data) in chunks {
            let Some(data) = data else {
                locations[index(*chunk)] = 0;
                continue;
            };
            let mut content = Vec::with_capacity(CHUNK_HEADER + data.len() + SECTOR);
            if is_external(data.len()) {
                files::replace(&self.external_file(*chunk), data)?;
                content.extend(1_u32.to_be_bytes());
                content.push(ZLIB | EXTERNAL);
            } else {
                content.extend((data.len() as u32 + 1).to_be_bytes());
                content.push(ZLIB);
                content.extend(data);
            }
            content.resize(content.len().next_multiple_of(SECTOR), 0);

            let count = content.len() / SECTOR;
            let start = self.find_free(count);
            let location = u32::try_from(start << 8 | count)
                .map_err(|_| io::Error::new(ErrorKind::FileTooLarge, "the region file is full"))?;
            self.add_user(location);
            self.file.seek(SeekFrom::Start((start * SECTOR) as u64))?;
            self.file.write_all(&content)?;
            locations[index(*chunk)] = location;
        }
        self.file.sync_data()
    }

    fn write_header(&mut self, locations: &[u32; CHUNKS], times: &[u32; CHUNKS]) -> io::Result<()> {
        let header: Vec<u8> = locations
            .iter()
            .chain(times)
            .flat_map(|number| number.to_be_bytes())
            .collect();
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header)?;
        self.file.sync_data()
    }

    /// Returns the first of `count` free sectors in a row.
    fn find_free(&self, count: usize) -> usize {
        let mut start = HEADER_SECTORS;
        for (sector, users) in self.used.iter().enumerate().skip(HEADER_SECTORS) {
            if *users > 0 {
                start = sector + 1;
            } else if sector + 1 - start == count {
                break;
            }
        }
        start
    }

    fn add_user(&mut self, location: u32) {
        let Some((start, count)) = sectors(location) else {
            return;
        };
        // A damaged location must not make the list huge.
        let end = start + count;
        if end > self.used.len() + MAX_SECTORS {
            return;
        }
        self.used.resize(self.used.len().max(end), 0);
        for users in &mut self.used[start..end] {
            *users = users.saturating_add(1);
        }
    }

    fn remove_user(&mut self, location: u32) {
        if let Some((start, count)) = sectors(location)
            && let Some(used) = self.used.get_mut(start..start + count)
        {
            for users in used {
                *users = users.saturating_sub(1);
            }
        }
    }

    fn external_file(&self, chunk: ChunkPos) -> PathBuf {
        self.dir.join(format!("c.{}.{}.mcc", chunk.x, chunk.z))
    }
}

/// Returns the data in the form that [`Region::write`] expects.
pub(super) fn compress(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut compressed = Vec::new();
    ZlibEncoder::new(data, Compression::fast()).read_to_end(&mut compressed)?;
    Ok(compressed)
}

fn decompress(compression: u8, data: &[u8]) -> Result<Vec<u8>, RegionError> {
    let mut result = Vec::new();
    // One more byte to notice that there is too much.
    let limit = MAX_CHUNK_SIZE as u64 + 1;
    match compression {
        GZIP => GzDecoder::new(data).take(limit).read_to_end(&mut result),
        ZLIB => ZlibDecoder::new(data).take(limit).read_to_end(&mut result),
        UNCOMPRESSED => data.take(limit).read_to_end(&mut result),
        LZ4 => return Err(RegionError::UnsupportedCompression("lz4")),
        CUSTOM => return Err(RegionError::UnsupportedCompression("custom")),
        other => return Err(RegionError::UnknownCompression(other)),
    }
    .map_err(RegionError::InvalidData)?;
    if result.len() > MAX_CHUNK_SIZE {
        return Err(RegionError::TooLarge);
    }
    Ok(result)
}

/// The position of a chunk in the tables of its region.
fn index(chunk: ChunkPos) -> usize {
    ((chunk.z & 31) * 32 + (chunk.x & 31)) as usize
}

/// Returns the first sector and the number of sectors. `None` if the chunk does
/// not exist or the location is invalid.
fn sectors(location: u32) -> Option<(usize, usize)> {
    let (start, count) = ((location >> 8) as usize, (location & 0xFF) as usize);
    (start >= HEADER_SECTORS && count > 0).then_some((start, count))
}

fn is_external(data_length: usize) -> bool {
    CHUNK_HEADER + data_length > MAX_SECTORS * SECTOR
}

fn now() -> u32 {
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
    since_1970.map_or(0, |time| time.as_secs() as u32)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::collections::HashMap;
    use std::fs;

    use proptest::prelude::*;
    use tempfile::TempDir;

    use super::*;
    use crate::storage::test_dir;

    const POS: RegionPos = RegionPos { x: -1, z: 0 };
    const A: ChunkPos = ChunkPos { x: -32, z: 0 };
    const B: ChunkPos = ChunkPos { x: -1, z: 31 };

    /// Data that cannot be compressed.
    fn noise(length: usize, seed: u64) -> Vec<u8> {
        let mut state = seed + 1;
        let next = std::iter::repeat_with(|| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 56) as u8
        });
        next.take(length).collect()
    }

    fn save(region: &mut Region, chunk: ChunkPos, data: &[u8]) {
        let data = compress(data).expect("memory");
        region
            .write(&[(chunk, Some(data))])
            .expect("a writable file");
    }

    fn load(region: &mut Region, chunk: ChunkPos) -> Option<Vec<u8>> {
        region.read(chunk).expect("valid data")
    }

    fn reopen(dir: &TempDir) -> Region {
        Region::open(dir.path(), POS).expect("an existing file")
    }

    #[test]
    fn chunks_can_be_removed() {
        let dir = test_dir();
        let pos = RegionPos::from(A);
        let mut region = Region::open(dir.path(), pos).expect("a writable directory");
        let other = ChunkPos { x: 3, z: 0 };
        let large = Some(vec![7; 300 * SECTOR]);
        let chunks = [
            (A, large),
            (other, Some(compress(b"other").expect("memory"))),
        ];
        region.write(&chunks).expect("a writable file");
        assert!(region.external_file(A).exists());
        region.write(&[(A, None)]).expect("a writable file");
        assert!(!region.external_file(A).exists());
        for mut region in [
            region,
            Region::open(dir.path(), pos).expect("a region file"),
        ] {
            assert_eq!(region.read(A).expect("valid"), None);
            assert_eq!(region.read(other).expect("valid"), Some(b"other".into()));
            // Its place is free again.
            assert_eq!(region.find_free(1), HEADER_SECTORS);
        }
    }

    #[test]
    fn chunks_survive_closing_the_file() {
        let dir = test_dir();
        let mut region = reopen(&dir);
        assert_eq!(load(&mut region, A), None);

        save(&mut region, A, b"first");
        save(&mut region, B, &noise(10_000, 0));
        save(&mut region, A, b"second");
        drop(region);

        let mut region = reopen(&dir);
        assert_eq!(load(&mut region, A).as_deref(), Some(&b"second"[..]));
        assert_eq!(load(&mut region, B), Some(noise(10_000, 0)));
        assert_eq!(load(&mut region, ChunkPos { x: -2, z: 31 }), None);
    }

    #[test]
    fn file_has_the_layout_of_vanilla() {
        let dir = test_dir();
        let chunk = ChunkPos { x: -30, z: 3 };
        save(&mut reopen(&dir), chunk, b"text");

        let file = fs::read(dir.path().join("r.-1.0.mca")).expect("a file");
        let number =
            |start: usize| u32::from_be_bytes(file[start..start + 4].try_into().expect("4 bytes"));
        // Three rows of 32 chunks and the third one in its row.
        let entry = (3 * 32 + 2) * 4;
        for start in (0..8192).step_by(4) {
            let is_used = start % 4096 == entry;
            assert_eq!(number(start) != 0, is_used, "{start}");
        }
        // One sector after the two with the tables.
        assert_eq!(number(entry), 2 << 8 | 1);
        assert_eq!(file.len(), 3 * 4096);
        let compressed = compress(b"text").expect("memory");
        assert_eq!(number(8192) as usize, compressed.len() + 1);
        assert_eq!(file[8196], 2);
        assert!(file[8197..].starts_with(&compressed));
    }

    #[test]
    fn largest_chunk_in_the_region_file_has_255_sectors() {
        let dir = test_dir();
        let mut region = reopen(&dir);
        let mut save = |length: usize| {
            region
                .write(&[(A, Some(vec![0; length]))])
                .expect("a writable file");
            dir.path().join("c.-32.0.mcc").exists()
        };
        assert!(!save(255 * 4096 - 5));
        assert!(save(255 * 4096 - 4));
    }

    #[test]
    fn data_that_gets_enormous_is_rejected() {
        let bomb = compress(&vec![0; MAX_CHUNK_SIZE + 1]).expect("memory");
        assert!(bomb.len() < MAX_CHUNK_SIZE / 100);
        let result = decompress(ZLIB, &bomb);
        assert!(matches!(result, Err(RegionError::TooLarge)));
    }

    #[test]
    fn free_sectors_are_used_again() {
        let dir = test_dir();
        let mut region = reopen(&dir);
        for version in 0..50 {
            save(&mut region, A, &noise(9000, version));
            save(&mut region, B, &noise(100, version));
        }
        // The header, two versions of three sectors and two of one sector.
        let size = fs::metadata(POS.path(dir.path())).expect("a file").len();
        assert!(size <= (2 + 2 * 3 + 2) * 4096, "{size}");
    }

    #[test]
    fn large_chunk_moves_into_its_own_file_and_back() {
        let dir = test_dir();
        let mut region = reopen(&dir);
        let file = dir.path().join("c.-32.0.mcc");

        let large = noise(1_100_000, 1);
        save(&mut region, A, &large);
        assert!(file.exists());
        assert_eq!(load(&mut reopen(&dir), A), Some(large));

        save(&mut region, A, b"small");
        assert!(!file.exists());
        assert_eq!(load(&mut region, A).as_deref(), Some(&b"small"[..]));
    }

    #[test]
    fn interrupted_write_keeps_the_old_data() {
        let dir = test_dir();
        let mut region = reopen(&dir);
        save(&mut region, A, b"old A");
        save(&mut region, B, b"old B");
        let path = POS.path(dir.path());
        let before = fs::read(&path).expect("a file");
        save(&mut region, A, &noise(5000, 2));
        let after = fs::read(&path).expect("a file");
        drop(region);

        // The new data is written before the header, so with the old header and
        // any part of the new data nothing may be lost.
        for end in (8192..=after.len()).step_by(1111) {
            let mut torn = after.clone();
            torn[..8192].copy_from_slice(&before[..8192]);
            let old_end = before.len().max(end);
            torn.truncate(old_end);
            if end < before.len() {
                torn[end..].copy_from_slice(&before[end..]);
            }
            fs::write(&path, torn).expect("a writable file");
            let mut region = reopen(&dir);
            assert_eq!(load(&mut region, A).as_deref(), Some(&b"old A"[..]));
            assert_eq!(load(&mut region, B).as_deref(), Some(&b"old B"[..]));
        }
    }

    #[test]
    fn damaged_places_are_reported() {
        let dir = test_dir();
        save(&mut reopen(&dir), A, &noise(9000, 3));
        save(&mut reopen(&dir), B, b"fine");
        let path = POS.path(dir.path());
        let good = fs::read(&path).expect("a file");
        let start = u32::from_be_bytes([0, good[0], good[1], good[2]]) as usize * 4096;

        let damage =
            |name: &str, change: &dyn Fn(&mut Vec<u8>), check: &dyn Fn(RegionError) -> bool| {
                let mut bad = good.clone();
                change(&mut bad);
                fs::write(&path, bad).expect("a writable file");
                let mut region = reopen(&dir);
                let error = region.read(A).expect_err(name);
                assert!(check(error), "{name}");
                // Everything else still works, also saving the chunk again.
                assert_eq!(
                    load(&mut region, B).as_deref(),
                    Some(&b"fine"[..]),
                    "{name}"
                );
                save(&mut region, A, b"new");
                assert_eq!(
                    load(&mut region, B).as_deref(),
                    Some(&b"fine"[..]),
                    "{name}"
                );
                assert_eq!(load(&mut region, A).as_deref(), Some(&b"new"[..]), "{name}");
            };
        let is_length = |error| matches!(error, RegionError::InvalidLength);
        let is_location = |error| matches!(error, RegionError::InvalidLocation);
        damage(
            "location in the header",
            &|data| data[..4].copy_from_slice(&[0, 0, 1, 1]),
            &is_location,
        );
        damage("no sectors", &|data| data[3] = 0, &is_location);
        damage(
            "location after the end",
            &|data| data[..4].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]),
            &is_location,
        );
        damage(
            "length of zero",
            &|data| data[start..start + 4].fill(0),
            &is_length,
        );
        damage(
            "huge length",
            &|data| data[start..start + 4].fill(0xFF),
            &is_length,
        );
        damage(
            "unknown compression",
            &|data| data[start + 4] = 9,
            &|error| matches!(error, RegionError::UnknownCompression(9)),
        );
        damage("lz4", &|data| data[start + 4] = 4, &|error| {
            matches!(error, RegionError::UnsupportedCompression("lz4"))
        });
        damage("missing file", &|data| data[start + 4] |= 128, &|error| {
            matches!(error, RegionError::MissingFile(_))
        });
        damage(
            "changed data",
            &|data| data[start + 100..start + 4000].fill(7),
            &|error| matches!(error, RegionError::InvalidData(_)),
        );
    }

    #[test]
    fn chunks_with_common_sectors_do_not_overwrite_each_other() {
        let dir = test_dir();
        save(&mut reopen(&dir), A, b"both");
        let path = POS.path(dir.path());
        let mut data = fs::read(&path).expect("a file");
        let entry = index(B) * 4;
        data.copy_within(..4, entry);
        fs::write(&path, data).expect("a writable file");

        let mut region = reopen(&dir);
        save(&mut region, A, b"new A");
        // Must not get the sector that B still uses.
        save(&mut region, ChunkPos { x: -5, z: 5 }, b"other");

        assert_eq!(load(&mut region, B).as_deref(), Some(&b"both"[..]));
    }

    #[test]
    fn truncated_files_never_cause_a_panic() {
        let dir = test_dir();
        save(&mut reopen(&dir), A, &noise(5000, 4));
        let path = POS.path(dir.path());
        let good = fs::read(&path).expect("a file");
        for length in (0..good.len()).step_by(499) {
            fs::write(&path, &good[..length]).expect("a writable file");
            let mut region = reopen(&dir);
            let _ = region.read(A);
            save(&mut region, B, b"new");
            assert_eq!(load(&mut region, B).as_deref(), Some(&b"new"[..]));
        }
    }

    #[test]
    fn lost_list_of_chunks_is_noticed() {
        let dir = test_dir();
        assert!(!reopen(&dir).is_list_lost());
        save(&mut reopen(&dir), A, b"data");
        assert!(!reopen(&dir).is_list_lost());

        let path = POS.path(dir.path());
        let mut data = fs::read(&path).expect("a file");
        data[..4096].fill(0);
        fs::write(&path, data).expect("a writable file");
        assert!(reopen(&dir).is_list_lost());
    }

    #[test]
    fn all_usual_compression_types_can_be_read() {
        let mut gzip = Vec::new();
        flate2::read::GzEncoder::new(&b"text"[..], Compression::fast())
            .read_to_end(&mut gzip)
            .expect("memory");
        for (kind, data) in [
            (1, gzip),
            (2, compress(b"text").expect("memory")),
            (3, b"text".to_vec()),
        ] {
            assert_eq!(decompress(kind, &data).expect("valid"), b"text");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(12))]
        #[test]
        fn behaves_like_a_map(
            steps in prop::collection::vec((0..40_i32, 0..20_000_usize, any::<bool>()), 1..40),
        ) {
            let dir = test_dir();
            let mut expected = HashMap::new();
            let mut region = reopen(&dir);
            for (number, (chunk, length, reopens)) in steps.into_iter().enumerate() {
                let chunk = ChunkPos { x: -1 - chunk % 32, z: chunk / 32 };
                let data = noise(length, number as u64);
                save(&mut region, chunk, &data);
                expected.insert(chunk, data);
                if reopens {
                    region = reopen(&dir);
                }
                for (chunk, data) in &expected {
                    let loaded = load(&mut region, *chunk);
                    prop_assert_eq!(loaded.as_ref(), Some(data));
                }
            }
        }
    }
}
