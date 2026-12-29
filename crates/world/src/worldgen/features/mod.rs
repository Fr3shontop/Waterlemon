//! Everything that is added to the ground: ores, lakes, trees and plants.

mod area;
mod blocks;
mod coral;
mod dripstone;
mod dungeon;
mod geode;
mod ground;
mod iceberg;
mod multiface;
mod mushroom;
mod order;
mod patch;
mod place_set;
mod placement;
mod plants;
mod predicate;
mod provider;
mod root_system;
mod sculk;
mod tree;

use std::collections::BTreeMap;

use serde::Deserialize;

pub use self::area::Area;
use self::area::{Pos, above};
use self::dripstone::{LargeDripstone, Speleothem, SpeleothemCluster};
use self::geode::Geode;
use self::ground::{BlockBlob, BlockColumn, Disk, Lake, Ore, Spike, Spring, UnderwaterMagma};
use self::iceberg::Iceberg;
use self::multiface::MultifaceGrowth;
use self::mushroom::HugeMushroom;
use self::patch::VegetationPatch;
use self::placement::Placement;
use self::provider::StateProvider;
use self::root_system::RootSystem;
use self::sculk::SculkPatch;
use self::tree::{Bamboo, FallenTree, Tree};
use super::WorldgenError;
use super::biome::Biome;
use super::parameters::Parameters;
use super::random::WorldRandom;
use super::values::{Layers, Weighted, pick};

/// What all features of a world have in common
#[derive(Debug, Clone, Copy)]
pub struct World<'a> {
    pub parameters: &'static Parameters,
    pub biomes: &'a [&'static Biome],
    pub layers: Layers,
    pub sea_level: i32,
    pub seed: i64,
}

/// What a feature needs in order to be placed
#[derive(Debug)]
pub struct Site<'a> {
    pub world: World<'a>,
    pub area: Area<'a>,
    pub random: WorldRandom,
    /// Depends on the chunk only. Few features use it.
    pub region_random: WorldRandom,
    /// Places that the placements of a feature found and that are not used yet
    pub places: Vec<Pos>,
}

impl Site<'_> {
    fn repeat(&mut self, pos: Pos, count: i32) {
        self.places.extend((0..count).map(|_| pos));
    }

    fn biome(&self, pos: Pos) -> &'static Biome {
        self.world.biomes[usize::from(self.area.biomes.of_block(pos))]
    }

    /// Whether snow falls and water freezes at the place.
    fn is_cold(&self, pos: Pos) -> bool {
        self.biome(pos).is_cold(pos, self.world.sea_level)
    }

    fn has_snowfall(&self, pos: Pos) -> bool {
        self.biome(pos).has_precipitation && self.is_cold(pos)
    }

    /// Remembers to check the next two blocks above a changed one.
    fn check_above_later(&mut self, mut pos: Pos) {
        for _ in 0..2 {
            pos = above(pos);
            if self.area.is_air(pos) {
                return;
            }
            self.area.check_later(pos);
        }
    }
}

/// A feature with the rules about its places
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    feature: Link<Feature>,
    placement: Vec<Placement>,
}

/// Another entry of the data: its name or everything about it
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Link<T> {
    Named(String),
    Inline(Box<T>),
}

impl<T> Link<T> {
    fn find<'a>(&'a self, entries: &'a BTreeMap<String, T>) -> Option<&'a T> {
        match self {
            Self::Named(name) => entries.get(name),
            Self::Inline(entry) => Some(entry),
        }
    }
}

impl Link<Placed> {
    fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        self.find(&site.world.parameters.placed_feature)
            .is_some_and(|placed| placed.place(site, pos))
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Feature {
    NoOp,
    SimpleBlock {
        to_place: StateProvider,
        /// Whether the block changes soon after the chunk is used.
        #[serde(default)]
        schedule_tick: bool,
    },
    Ore(Ore),
    Disk(Disk),
    #[serde(rename = "spring_feature")]
    Spring(Spring),
    Lake(Lake),
    Geode(Geode),
    BlockColumn(BlockColumn),
    BlockBlob(BlockBlob),
    Spike(Spike),
    BlueIce,
    Iceberg(Iceberg),
    FreezeTopLayer,
    Vines,
    HugeBrownMushroom(HugeMushroom),
    HugeRedMushroom(HugeMushroom),
    MonsterRoom,
    Speleothem(Speleothem),
    SpeleothemCluster(SpeleothemCluster),
    LargeDripstone(LargeDripstone),
    UnderwaterMagma(UnderwaterMagma),
    MultifaceGrowth(MultifaceGrowth),
    SculkPatch(SculkPatch),
    VegetationPatch(VegetationPatch),
    WaterloggedVegetationPatch(VegetationPatch),
    RootSystem(RootSystem),
    Tree(Box<Tree>),
    FallenTree(FallenTree),
    Bamboo(Bamboo),
    CoralTree {
        feature: Link<Placed>,
    },
    CoralClaw {
        feature: Link<Placed>,
    },
    /// The first one whose chance comes true
    RandomSelector {
        features: Vec<Chance>,
        default: Link<Placed>,
    },
    WeightedRandomSelector {
        features: Vec<Weighted<Link<Placed>>>,
    },
    SimpleRandomSelector {
        features: Vec<Link<Placed>>,
    },
    RandomBooleanSelector {
        feature_true: Link<Placed>,
        feature_false: Link<Placed>,
    },
    /// One after the other as long as they can be placed
    Sequence {
        features: Vec<Link<Placed>>,
    },
    Overlay {
        features: Vec<Link<Placed>>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chance {
    chance: f32,
    feature: Link<Placed>,
}

impl Feature {
    /// Returns whether it could be placed.
    fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        match self {
            Self::NoOp => true,
            Self::SimpleBlock {
                to_place,
                schedule_tick,
            } => {
                let Some(state) = to_place.choose(site, pos) else {
                    return false;
                };
                let is_placed = plants::place(site, state, pos);
                if is_placed && *schedule_tick {
                    site.area.check_later(pos);
                }
                is_placed
            }
            Self::Ore(ore) => ore.place(site, pos),
            Self::Disk(disk) => disk.place(site, pos),
            Self::Spring(spring) => spring.place(site, pos),
            Self::Lake(lake) => lake.place(site, pos),
            Self::Geode(geode) => geode.place(site, pos),
            Self::BlockColumn(column) => column.place(site, pos),
            Self::BlockBlob(blob) => blob.place(site, pos),
            Self::Spike(spike) => spike.place(site, pos),
            Self::BlueIce => ground::place_blue_ice(site, pos),
            Self::Iceberg(iceberg) => iceberg.place(site, pos),
            Self::FreezeTopLayer => ground::freeze_surface(site, pos),
            Self::Vines => ground::place_vine(site, pos),
            Self::HugeBrownMushroom(mushroom) => mushroom.place_brown(site, pos),
            Self::HugeRedMushroom(mushroom) => mushroom.place_red(site, pos),
            Self::MonsterRoom => dungeon::place(site, pos),
            Self::Speleothem(tip) => tip.place(site, pos),
            Self::SpeleothemCluster(cluster) => cluster.place(site, pos),
            Self::LargeDripstone(column) => column.place(site, pos),
            Self::UnderwaterMagma(magma) => magma.place(site, pos),
            Self::MultifaceGrowth(plant) => plant.place(site, pos),
            Self::SculkPatch(patch) => patch.place(site, pos),
            Self::VegetationPatch(patch) => patch.place(site, pos),
            Self::WaterloggedVegetationPatch(patch) => patch.place_in_water(site, pos),
            Self::RootSystem(roots) => roots.place(site, pos),
            Self::Tree(tree) => tree.place(site, pos),
            Self::FallenTree(tree) => {
                tree.place(site, pos);
                true
            }
            Self::Bamboo(bamboo) => bamboo.place(site, pos),
            Self::CoralTree { feature } => {
                coral::place_tree(feature, site, pos);
                true
            }
            Self::CoralClaw { feature } => coral::place_claw(feature, site, pos),
            Self::RandomSelector { features, default } => {
                let mut choices = features.iter();
                let choice = choices.find(|choice| site.random.float() < choice.chance);
                let link = choice.map_or(default, |choice| &choice.feature);
                link.place(site, pos)
            }
            Self::WeightedRandomSelector { features } => {
                pick(features, &mut site.random).is_some_and(|link| link.place(site, pos))
            }
            Self::SimpleRandomSelector { features } => {
                let index = site.random.below(features.len() as i32);
                features[index as usize].place(site, pos)
            }
            Self::RandomBooleanSelector {
                feature_true,
                feature_false,
            } => {
                let is_first = site.random.bool();
                let link = if is_first {
                    feature_true
                } else {
                    feature_false
                };
                link.place(site, pos)
            }
            Self::Sequence { features } => features.iter().all(|link| link.place(site, pos)),
            Self::Overlay { features } => {
                let results = features.iter().map(|link| link.place(site, pos));
                results.fold(false, |any, is_placed| any | is_placed)
            }
        }
    }
}

impl Placed {
    /// Places the feature without regard to the biomes. Returns whether it could
    /// be placed at least once.
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        self.place_from(0, site, pos, u64::MAX)
    }

    /// Applies the rules about places from one of them on. `biomes` are those
    /// that have the feature, one bit for each.
    fn place_from(&self, rule: usize, site: &mut Site<'_>, pos: Pos, biomes: u64) -> bool {
        let Some(placement) = self.placement.get(rule) else {
            let feature = self.feature.find(&site.world.parameters.feature);
            return feature.is_some_and(|feature| feature.place(site, pos));
        };
        let start = site.places.len();
        placement.spread(site, pos, biomes);
        let mut is_placed = false;
        for index in start..site.places.len() {
            let pos = site.places[index];
            is_placed |= self.place_from(rule + 1, site, pos, biomes);
        }
        site.places.truncate(start);
        is_placed
    }
}

/// The features of the biomes in the order in which they are placed
#[derive(Debug)]
pub struct Decorations(Vec<Vec<Decoration>>);

#[derive(Debug, Clone, Copy)]
struct Decoration {
    /// Missing if the feature needs files of the official game. It still counts
    /// for the random numbers of the others.
    placed: Option<&'static Placed>,
    /// The biomes that have the feature in this step, one bit for each
    in_step: u64,
    /// The biomes that have it in any step
    biomes: u64,
}

impl Decorations {
    /// The order of the biomes decides about the order of the features.
    pub fn new(parameters: &'static Parameters, biomes: &[&Biome]) -> Result<Self, WorldgenError> {
        if biomes.len() > 64 {
            return Err(WorldgenError::Invalid("too many biomes"));
        }
        let lists = biomes.iter().map(|biome| biome.features.as_slice());
        let lists = lists.collect::<Vec<_>>();
        let bits = |has_feature: &dyn Fn(&[Vec<String>]) -> bool| {
            let bits = lists.iter().enumerate();
            let bits = bits.map(|(index, steps)| u64::from(has_feature(steps)) << index);
            bits.fold(0, |all, bit| all | bit)
        };
        let steps = order::sort(&lists)?.into_iter().enumerate();
        let steps = steps.map(|(step, names)| {
            let decorations = names.into_iter().map(|name| Decoration {
                placed: parameters.placed_feature.get(name),
                in_step: bits(&|steps| {
                    let mut names = steps.get(step).into_iter().flatten();
                    names.any(|other| other == name)
                }),
                biomes: bits(&|steps| steps.iter().flatten().any(|other| other == name)),
            });
            decorations.collect()
        });
        Ok(Self(steps.collect()))
    }

    /// Adds the features of the chunk in the middle.
    pub fn place(&self, site: &mut Site<'_>) {
        let center = site.area.center();
        let origin = [center.x * 16, site.world.layers.bottom, center.z * 16];
        let chunks = site.area.chunks.iter();
        let present = chunks.fold(0, |all, chunk| all | chunk.biomes.present());
        let corner = [origin[0], origin[2]];
        let seed = site.random.seed_for_decoration(site.world.seed, corner);
        for (step, decorations) in (0..).zip(&self.0) {
            for (index, decoration) in (0..).zip(decorations) {
                let Some(placed) = decoration.placed else {
                    continue;
                };
                if decoration.in_step & present != 0 {
                    site.random.seed_for_feature(seed, index, step);
                    placed.place_from(0, site, origin, decoration.biomes);
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// All names of features in a part of the data
    fn names<'a>(value: &'a serde_json::Value, found: &mut BTreeSet<&'a str>) {
        match value {
            serde_json::Value::Object(fields) => {
                for (key, value) in fields {
                    let entries = match key.as_str() {
                        "features" | "default" | "feature" | "feature_true" | "feature_false" => {
                            value
                                .as_array()
                                .map_or(std::slice::from_ref(value), Vec::as_slice)
                        }
                        _ => &[],
                    };
                    found.extend(entries.iter().filter_map(serde_json::Value::as_str));
                    names(value, found);
                }
            }
            serde_json::Value::Array(values) => {
                for value in values {
                    names(value, found);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn only_features_with_files_of_the_game_are_missing() {
        let data = serde_json::from_str(waterlemon_data::WORLDGEN).expect("the data");
        let data: serde_json::Value = data;
        let parameters = Parameters::get().expect("the parameters");
        let mut found = BTreeSet::new();
        names(&data["feature"], &mut found);
        names(&data["placed_feature"], &mut found);
        assert!(found.len() > 100, "{}", found.len());
        let biomes = parameters.biome.values().flat_map(|biome| &biome.features);
        found.extend(biomes.flatten().map(String::as_str));

        found.retain(|name| {
            !parameters.placed_feature.contains_key(*name)
                && !parameters.feature.contains_key(*name)
        });
        let expected = [
            "desert_well",
            "fossil_lower",
            "fossil_upper",
            "rooted_sulfur_spring",
        ];
        assert_eq!(Vec::from_iter(found), expected);
    }
}
