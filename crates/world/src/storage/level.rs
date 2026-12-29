//! The files that describe a whole world.

use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::{GzDecoder, GzEncoder};
use tracing::warn;
use waterlemon_common::{BlockPos, TARGET_VERSION, files};
use waterlemon_nbt::{Compound, Tag, read_file, write_file};

use crate::worldgen::WorldgenError;
use crate::{Dimension, Generator};

/// These files are small. Protects against damaged ones.
const MAX_SIZE: usize = 16 * 1024 * 1024;
const SERVER_BRAND: &str = "Waterlemon";

/// What is known about a world apart from its chunks.
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    pub generator: Generator,
    /// Where new players appear.
    pub spawn: BlockPos,
    /// Whether somebody has looked for a good place already
    pub(super) has_spawn: bool,
    /// The age of the world in ticks.
    pub time: i64,
    /// Ticks of the clock that moves the sun.
    pub day_time: i64,
    /// The saved values that the server does not use.
    other: Compound,
}

/// Why a world cannot be opened or saved.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("cannot access {}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} is damaged: {reason}", path.display())]
    Damaged { path: PathBuf, reason: String },
    #[error(
        "the data was saved by another version of the game (data version {found}), \
        only {name} ({}) is supported", TARGET_VERSION.data_version, name = TARGET_VERSION.name
    )]
    Version { found: i32 },
    #[error("{} is missing, but the world has chunks", .0.display())]
    MissingLevel(PathBuf),
    #[error("another program uses the world {}", .0.display())]
    InUse(PathBuf),
    #[error("the world cannot be created: {0}")]
    Generator(String),
    #[error("{0} parts of the world could not be saved, see the log")]
    Unsaved(usize),
}

impl StorageError {
    pub(super) fn generator(error: &WorldgenError) -> Self {
        Self::Generator(error.to_string())
    }

    pub(super) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_owned();
        |source| Self::Io { path, source }
    }

    fn damaged(path: &Path, reason: impl ToString) -> Self {
        Self::Damaged {
            path: path.to_owned(),
            reason: reason.to_string(),
        }
    }
}

impl Level {
    pub(super) fn new(generator: Generator, name: &str) -> Self {
        let difficulty = tags([
            ("difficulty", text("normal")),
            ("hardcore", Tag::Byte(0)),
            ("locked", Tag::Byte(0)),
        ]);
        Self {
            generator,
            spawn: generator.provisional_spawn(),
            has_spawn: generator == Generator::Flat,
            time: 0,
            day_time: 0,
            other: tags([
                ("LevelName", text(name)),
                ("GameType", Tag::Int(0)),
                ("allowCommands", Tag::Byte(0)),
                ("initialized", Tag::Byte(1)),
                ("difficulty_settings", Tag::Compound(difficulty)),
            ]),
        }
    }

    /// Returns `None` if there is no world in the directory yet.
    pub(super) fn load(dir: &Path) -> Result<Option<Self>, StorageError> {
        let path = dir.join("level.dat");
        let Some((mut root, _)) = read_newest(&path)? else {
            if dir.join("dimensions").exists() {
                return Err(StorageError::MissingLevel(path));
            }
            return Ok(None);
        };
        let Some(Tag::Compound(mut other)) = root.remove("Data") else {
            return Err(StorageError::damaged(&path, "Data is missing"));
        };
        check_version(&path, &other)?;

        let generator = load_generator(dir)?;
        let time = match other.remove("Time") {
            Some(Tag::Long(time)) => time.max(0),
            _ => 0,
        };
        let spawn = other.get("spawn").and_then(spawn_position);
        Ok(Some(Self {
            generator,
            has_spawn: spawn.is_some() || generator == Generator::Flat,
            spawn: spawn.unwrap_or_else(|| generator.provisional_spawn()),
            time,
            day_time: load_day_time(dir).unwrap_or(time),
            other,
        }))
    }

    /// Writes the files that never change afterwards.
    pub(super) fn create(&self, dir: &Path) -> Result<(), StorageError> {
        let path = settings_path(dir);
        let data = path.parent().unwrap_or(dir);
        std::fs::create_dir_all(data).map_err(StorageError::io(data))?;
        let settings = tags([
            ("seed", Tag::Long(self.generator.seed())),
            ("generate_structures", Tag::Byte(1)),
            ("bonus_chest", Tag::Byte(0)),
            ("dimensions", dimensions(self.generator)),
        ]);
        files::replace(&path, &compress(&saved_data(settings))).map_err(StorageError::io(&path))?;
        // Last, because this file says that the world is complete.
        self.save(dir)
    }

    pub(super) fn save(&self, dir: &Path) -> Result<(), StorageError> {
        let path = clocks_path(dir);
        let mut clocks = match read(&path) {
            Ok(Some(mut file)) => match file.remove("data") {
                Some(Tag::Compound(clocks)) => clocks,
                _ => Compound::new(),
            },
            _ => Compound::new(),
        };
        let clock = clocks
            .entry(Dimension::OVERWORLD.name.into())
            .or_insert_with(|| Tag::Compound(Compound::new()));
        if let Tag::Compound(clock) = clock {
            clock.insert("total_ticks".into(), Tag::Long(self.day_time));
        }
        files::replace(&path, &compress(&saved_data(clocks))).map_err(StorageError::io(&path))?;

        let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = since_1970.map_or(0, |time| time.as_millis() as i64);
        let version = tags([
            ("Name", text(TARGET_VERSION.name)),
            ("Id", Tag::Int(TARGET_VERSION.data_version)),
            ("Snapshot", Tag::Byte(0)),
            ("Series", text("main")),
        ]);
        let mut data = self.other.clone();
        data.extend(tags([
            ("DataVersion", Tag::Int(TARGET_VERSION.data_version)),
            // The number of the Anvil format.
            ("version", Tag::Int(19133)),
            ("Version", Tag::Compound(version)),
            ("Time", Tag::Long(self.time)),
            ("LastPlayed", Tag::Long(now)),
            ("WasModded", Tag::Byte(1)),
        ]));
        let BlockPos { x, y, z } = self.spawn;
        let spawn = data.entry("spawn".into()).or_insert_with(|| {
            Tag::Compound(tags([
                ("dimension", text(Dimension::OVERWORLD.name)),
                ("yaw", Tag::Float(0.0)),
                ("pitch", Tag::Float(0.0)),
            ]))
        });
        if let Tag::Compound(spawn) = spawn
            && self.has_spawn
        {
            spawn.insert("pos".into(), Tag::IntArray(vec![x, y, z]));
        }
        let brands = data.entry("ServerBrands".into());
        let brands = brands.or_insert_with(|| Tag::List(Vec::new()));
        if let Tag::List(brands) = brands
            && !brands.contains(&text(SERVER_BRAND))
        {
            brands.push(text(SERVER_BRAND));
        }
        let root = Compound::from([("Data".into(), Tag::Compound(data))]);
        let path = dir.join("level.dat");
        files::replace_and_keep_old(&path, &compress(&root)).map_err(StorageError::io(&path))
    }
}

fn settings_path(dir: &Path) -> PathBuf {
    dir.join("data/minecraft/world_gen_settings.dat")
}

fn clocks_path(dir: &Path) -> PathBuf {
    dir.join("data/minecraft/world_clocks.dat")
}

fn load_generator(dir: &Path) -> Result<Generator, StorageError> {
    let path = settings_path(dir);
    let file = read(&path)?.ok_or_else(|| StorageError::damaged(&path, "it is missing"))?;
    let Some(Tag::Long(seed)) = field(&file, &["data", "seed"]) else {
        return Err(StorageError::damaged(&path, "the seed is missing"));
    };
    let generator = [
        "data",
        "dimensions",
        Dimension::OVERWORLD.name,
        "generator",
        "type",
    ];
    Ok(match field(&file, &generator) {
        Some(Tag::String(name)) if name == "minecraft:flat" => Generator::Flat,
        _ => Generator::Terrain { seed: *seed },
    })
}

fn load_day_time(dir: &Path) -> Option<i64> {
    let file = read(&clocks_path(dir)).ok()??;
    match field(&file, &["data", Dimension::OVERWORLD.name, "total_ticks"])? {
        Tag::Long(time) => Some((*time).max(0)),
        _ => None,
    }
}

fn spawn_position(spawn: &Tag) -> Option<BlockPos> {
    let Tag::Compound(spawn) = spawn else {
        return None;
    };
    match spawn.get("pos")? {
        Tag::IntArray(pos) => match pos[..] {
            [x, y, z] => Some(BlockPos { x, y, z }),
            _ => None,
        },
        _ => None,
    }
}

/// Follows the names from compound to compound.
fn field<'a>(root: &'a Compound, names: &[&str]) -> Option<&'a Tag> {
    let (first, rest) = names.split_first()?;
    rest.iter()
        .try_fold(root.get(*first)?, |tag, name| match tag {
            Tag::Compound(compound) => compound.get(*name),
            _ => None,
        })
}

/// The common form of all files in `data`.
fn saved_data(data: Compound) -> Compound {
    tags([
        ("DataVersion", Tag::Int(TARGET_VERSION.data_version)),
        ("data", Tag::Compound(data)),
    ])
}

/// The dimensions of a normal or flat world in vanilla. This server only uses
/// the first one, but vanilla would not add the others later.
fn dimensions(generator: Generator) -> Tag {
    let dimension = |name: &str, generator: Tag| {
        let dimension = tags([("type", text(name)), ("generator", generator)]);
        (name.to_owned(), Tag::Compound(dimension))
    };
    let noise = |settings: &str, biomes: Compound| {
        Tag::Compound(tags([
            ("type", text("minecraft:noise")),
            ("settings", text(settings)),
            ("biome_source", Tag::Compound(biomes)),
        ]))
    };
    let preset = |name: &str| {
        tags([
            ("type", text("minecraft:multi_noise")),
            ("preset", text(name)),
        ])
    };
    let overworld = match generator {
        Generator::Flat => flat_generator(),
        Generator::Terrain { .. } => noise("minecraft:overworld", preset("minecraft:overworld")),
    };
    let nether = noise("minecraft:nether", preset("minecraft:nether"));
    let end = noise("minecraft:end", tags([("type", text("minecraft:the_end"))]));
    Tag::Compound(Compound::from([
        dimension(Dimension::OVERWORLD.name, overworld),
        dimension("minecraft:the_nether", nether),
        dimension("minecraft:the_end", end),
    ]))
}

fn flat_generator() -> Tag {
    let layer = |block: &str, height| {
        let layer = tags([("block", text(block)), ("height", Tag::Int(height))]);
        Tag::Compound(layer)
    };
    let layers = vec![
        layer("minecraft:bedrock", 1),
        layer("minecraft:dirt", 2),
        layer("minecraft:grass_block", 1),
    ];
    let settings = tags([
        ("biome", text("minecraft:plains")),
        ("features", Tag::Byte(0)),
        ("lakes", Tag::Byte(0)),
        ("layers", Tag::List(layers)),
        ("structure_overrides", Tag::List(Vec::new())),
    ]);
    Tag::Compound(tags([
        ("type", text("minecraft:flat")),
        ("settings", Tag::Compound(settings)),
    ]))
}

fn tags<const N: usize>(tags: [(&str, Tag); N]) -> Compound {
    tags.into_iter()
        .map(|(name, tag)| (name.into(), tag))
        .collect()
}

fn text(text: &str) -> Tag {
    Tag::String(text.into())
}

/// Makes sure that the content of a file has the format of the supported
/// version.
pub(super) fn check_version(path: &Path, content: &Compound) -> Result<(), StorageError> {
    match content.get("DataVersion") {
        Some(Tag::Int(version)) if *version == TARGET_VERSION.data_version => Ok(()),
        Some(Tag::Int(version)) => Err(StorageError::Version { found: *version }),
        _ => Err(StorageError::damaged(path, "DataVersion is missing")),
    }
}

/// Reads a file that was written by [`files::replace_and_keep_old`]. If it is
/// missing or damaged, returns the content of one of the other two files and
/// the reason.
pub(super) fn read_newest(
    path: &Path,
) -> Result<Option<(Compound, Option<StorageError>)>, StorageError> {
    let damage = match read(path) {
        Ok(Some(root)) => return Ok(Some((root, None))),
        Ok(None) => None,
        Err(error) => Some(error),
    };
    // They are there after an interruption while saving.
    for other in [files::new(path), files::old(path)] {
        if let Ok(Some(root)) = read(&other) {
            let reason = damage.as_ref().map(ToString::to_string);
            let (file, other) = (path.display(), other.display());
            warn!(%file, reason, %other, "a file is missing or damaged, using another one");
            return Ok(Some((root, damage)));
        }
    }
    damage.map_or(Ok(None), Err)
}

/// Reads a compressed NBT file. Returns `None` if it does not exist.
pub(super) fn read(path: &Path) -> Result<Option<Compound>, StorageError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(StorageError::io(path)(error)),
    };
    let mut data = Vec::new();
    // An error here means damaged data in nearly all cases.
    GzDecoder::new(io::BufReader::new(file))
        .take(MAX_SIZE as u64)
        .read_to_end(&mut data)
        .map_err(|error| StorageError::damaged(path, error))?;
    // The values in memory take more space than in the file.
    read_file(&mut &data[..], 8 * MAX_SIZE)
        .map(Some)
        .map_err(|error| StorageError::damaged(path, error))
}

pub(super) fn compress(root: &Compound) -> Vec<u8> {
    let mut data = Vec::new();
    // Fails only for texts longer than 64 KiB, which are never created here and
    // cannot have been read.
    let written = write_file(root, &mut data);
    debug_assert_eq!(written, Ok(()));
    let mut compressed = Vec::new();
    // Reading from and writing to memory cannot fail.
    let _ = GzEncoder::new(&data[..], Compression::default()).read_to_end(&mut compressed);
    compressed
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::storage::test_dir;

    const TERRAIN: Generator = Generator::Terrain { seed: -5 };

    fn created(generator: Generator) -> (TempDir, Level) {
        let dir = test_dir();
        let level = Level::new(generator, "A world");
        level.create(dir.path()).expect("a writable directory");
        (dir, level)
    }

    fn save(level: &Level, dir: &TempDir) {
        level.save(dir.path()).expect("a writable directory");
    }

    fn load(dir: &TempDir) -> Level {
        Level::load(dir.path()).expect("valid").expect("a world")
    }

    #[test]
    fn place_for_the_first_players_is_only_saved_if_it_is_known() {
        let (dir, _) = created(TERRAIN);
        assert!(!load(&dir).has_spawn);
        assert!(load(&created(Generator::Flat).0).has_spawn);
    }

    #[test]
    fn level_is_the_same_after_a_restart() {
        for generator in [Generator::Flat, TERRAIN] {
            let (dir, mut level) = created(generator);
            level.time = 1234;
            level.day_time = 99;
            level.spawn = BlockPos { x: 1, y: -2, z: 3 };
            level.has_spawn = true;
            save(&level, &dir);

            let mut loaded = load(&dir);
            assert_eq!(
                loaded.other.get("LevelName"),
                Some(&Tag::String("A world".into()))
            );
            assert_eq!(
                loaded.other.get("ServerBrands"),
                Some(&Tag::List(vec![text("Waterlemon")]))
            );
            loaded.other = level.other.clone();
            assert_eq!(loaded, level);
        }
        let empty = test_dir();
        assert_eq!(Level::load(empty.path()).expect("no error"), None);
    }

    /// Vanilla treats a world as experimental, warns the player and leaves out
    /// the missing dimensions unless all three of them are there.
    #[test]
    fn new_world_has_all_dimensions_of_vanilla() {
        for generator in [Generator::Flat, TERRAIN] {
            let (dir, _) = created(generator);
            let file = read(&settings_path(dir.path()))
                .expect("valid")
                .expect("a file");
            for name in ["overworld", "the_nether", "the_end"] {
                let name = format!("minecraft:{name}");
                let kind = field(&file, &["data", "dimensions", &name, "type"]);
                assert_eq!(kind, Some(&text(&name)));
            }
        }
    }

    #[test]
    fn unknown_values_are_kept() {
        let (dir, mut level) = created(TERRAIN);
        let spawn = tags([
            ("yaw", Tag::Float(90.0)),
            ("pos", Tag::IntArray(vec![1, 2, 3])),
        ]);
        level.other.extend(tags([
            ("mod:value", Tag::Int(7)),
            ("ServerBrands", Tag::List(vec![text("vanilla")])),
            ("spawn", Tag::Compound(spawn)),
        ]));
        save(&level, &dir);

        let mut loaded = load(&dir);
        assert_eq!(loaded.other.get("mod:value"), Some(&Tag::Int(7)));
        let brands = Tag::List(vec![text("vanilla"), text("Waterlemon")]);
        assert_eq!(loaded.other.get("ServerBrands"), Some(&brands));
        assert_eq!(
            field(&loaded.other, &["spawn", "yaw"]),
            Some(&Tag::Float(90.0))
        );
        loaded.spawn = BlockPos { x: 9, y: 8, z: 7 };
        save(&loaded, &dir);
        assert_eq!(load(&dir).spawn, loaded.spawn);
    }

    #[test]
    fn damaged_level_is_replaced_by_the_old_one() {
        let (dir, mut level) = created(TERRAIN);
        level.time = 10;
        save(&level, &dir);
        level.time = 20;
        save(&level, &dir);
        let time = || load(&dir).time;
        assert_eq!(time(), 20);

        let path = dir.path().join("level.dat");
        let good = fs::read(&path).expect("a file");
        fs::write(&path, &good[..good.len() / 2]).expect("a writable file");
        assert_eq!(time(), 10);
        // An interruption between the two renames.
        fs::rename(&path, files::new(&path)).expect("a file");
        assert_eq!(time(), 10);
        fs::write(files::new(&path), good).expect("a writable file");
        assert_eq!(time(), 20);

        fs::write(files::new(&path), b"nonsense").expect("a writable file");
        fs::write(files::old(&path), b"nonsense").expect("a writable file");
        fs::write(&path, b"nonsense").expect("a writable file");
        assert!(matches!(
            Level::load(dir.path()),
            Err(StorageError::Damaged { .. })
        ));
    }

    #[test]
    fn chunks_without_a_level_are_not_mixed_with_a_new_world() {
        let dir = test_dir();
        fs::create_dir_all(dir.path().join("dimensions")).expect("a writable directory");
        assert!(matches!(
            Level::load(dir.path()),
            Err(StorageError::MissingLevel(_))
        ));
    }

    #[test]
    fn worlds_of_other_versions_are_refused() {
        let (dir, _) = created(TERRAIN);
        let path = dir.path().join("level.dat");
        let data = Compound::from([("DataVersion".into(), Tag::Int(4440))]);
        let root = Compound::from([("Data".into(), Tag::Compound(data))]);
        fs::write(&path, compress(&root)).expect("a writable file");

        let error = Level::load(dir.path()).expect_err("an old world");
        assert!(matches!(error, StorageError::Version { found: 4440 }));
        assert!(error.to_string().contains("26.3 (5023)"), "{error}");
    }

    #[test]
    fn world_without_its_seed_is_not_opened() {
        let (dir, _) = created(TERRAIN);
        fs::write(settings_path(dir.path()), b"nonsense").expect("a writable file");
        assert!(matches!(
            Level::load(dir.path()),
            Err(StorageError::Damaged { .. })
        ));
        fs::remove_file(settings_path(dir.path())).expect("a file");
        assert!(matches!(
            Level::load(dir.path()),
            Err(StorageError::Damaged { .. })
        ));
    }
}
