//! Loading and saving the world with everything in it.

use std::collections::{HashMap, HashSet};

use tracing::warn;
use uuid::Uuid;
use waterlemon_common::ChunkPos;
use waterlemon_nbt::Compound;
use waterlemon_world::{StorageError, Unsaved};

use crate::entities::Entity;
use crate::world::World;

/// The entities of a loaded chunk that are on the disk.
#[derive(Debug, Default)]
pub struct StoredEntities {
    /// Those that this server cannot handle. They never change.
    unknown: Vec<Compound>,
    /// Whether there are others as well.
    has_known: bool,
}

impl World {
    /// Takes in loaded chunks with their entities and unloads those that nobody
    /// needs.
    pub fn update_chunks(&mut self) {
        for (chunk, entities) in self.chunks.take_loaded() {
            self.add_stored(chunk, entities);
        }
        let mut unused = self.chunks.unused();
        if unused.is_empty() {
            return;
        }
        // Some have to wait until the storage has room for them.
        for rejected in self.save_chunks(|chunk| unused.contains(&chunk)) {
            unused.remove(&rejected);
        }
        for chunk in &unused {
            self.chunks.unload(*chunk);
            self.stored.remove(chunk);
        }
        self.entities
            .retain(|_, entity| !unused.contains(&entity.chunk()));
    }

    fn add_stored(&mut self, chunk: ChunkPos, entities: Vec<Compound>) {
        let mut stored = StoredEntities::default();
        let mut known: HashSet<Uuid> = self.entities.values().map(|entity| entity.uuid).collect();
        for saved in entities {
            match Entity::from_nbt(&saved) {
                Some(entity) if entity.chunk() == chunk => {
                    stored.has_known = true;
                    if known.insert(entity.uuid) {
                        self.spawn(entity);
                    } else {
                        // Left over after a crash between saving two chunks.
                        warn!(?chunk, uuid = %entity.uuid, "removed a copy of an entity");
                    }
                }
                _ => stored.unknown.push(saved),
            }
        }
        self.stored.insert(chunk, stored);
    }

    /// Returns everything in the wanted chunks that is not on the disk in its
    /// current form.
    fn unsaved(&self, is_wanted: impl Fn(ChunkPos) -> bool) -> Vec<Unsaved> {
        let chunks = self.chunks.map.unsaved();
        let chunks = chunks.filter(|(chunk, _)| is_wanted(*chunk));
        let mut unsaved: Vec<_> = chunks
            .map(|(chunk, content)| Unsaved::Chunk(chunk, content))
            .collect();

        let stored = self.stored.iter();
        let mut known: HashMap<ChunkPos, Vec<Compound>> = stored
            .filter(|(chunk, stored)| stored.has_known && is_wanted(**chunk))
            .map(|(chunk, _)| (*chunk, Vec::new()))
            .collect();
        for entity in self.entities.values() {
            let chunk = entity.chunk();
            if is_wanted(chunk) && self.chunks.map.contains(chunk) {
                known.entry(chunk).or_default().push(entity.to_nbt());
            }
        }
        unsaved.extend(known.into_iter().map(|(chunk, known)| {
            let stored = self.stored.get(&chunk);
            let unknown = stored.map_or(&[][..], |stored| &stored.unknown);
            Unsaved::Entities(chunk, [unknown, &known].concat())
        }));
        unsaved
    }

    /// Asks the storage to save the wanted chunks. Returns those for which it
    /// has no room.
    fn save_chunks(&mut self, is_wanted: impl Fn(ChunkPos) -> bool) -> Vec<ChunkPos> {
        let unsaved = self.unsaved(is_wanted);
        for unsaved in &unsaved {
            match unsaved {
                Unsaved::Chunk(chunk, _) => self.chunks.map.set_unsaved(*chunk, false),
                Unsaved::Entities(chunk, entities) => {
                    let stored = self.stored.entry(*chunk).or_default();
                    stored.has_known = entities.len() > stored.unknown.len();
                }
                Unsaved::Player(..) => {}
            }
        }
        let rejected = self.chunks.save(unsaved, self.level.time).into_iter();
        let rejected = rejected.filter_map(|unsaved| match unsaved {
            Unsaved::Chunk(chunk, _) => {
                self.chunks.map.set_unsaved(chunk, true);
                Some(chunk)
            }
            Unsaved::Entities(chunk, _) => {
                // The list on the disk is an older one.
                self.stored.entry(chunk).or_default().has_known = true;
                Some(chunk)
            }
            Unsaved::Player(..) => None,
        });
        rejected.collect()
    }

    /// Asks the storage to save everything except for the players. Returns
    /// `false` if it has no room for something, which is saved the next time.
    pub fn save(&mut self) -> bool {
        let has_chunks = self.save_chunks(|_| true).is_empty();
        self.chunks.save_level(&self.level) && has_chunks
    }

    /// Saves everything and waits until it is on the disk.
    pub fn close(self, players: Vec<(Uuid, Compound)>) -> Result<(), StorageError> {
        let unsaved = self.unsaved(|_| true);
        self.chunks.close(unsaved, players, &self.level)
    }
}
