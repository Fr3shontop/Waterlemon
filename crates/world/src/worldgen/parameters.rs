//! The numbers that describe the overworld of vanilla.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

use super::WorldgenError;
use super::biome::Biome;
use super::carver::Carver;
use super::climate::ClimateTable;
use super::density::Function;
use super::features::{Feature, Placed};
use super::noise::NoiseParameters;
use super::surface::{ConditionEntry, RuleEntry};

/// More octaves would not make sense for the size of a world.
const MAX_OCTAVES: usize = 32;

/// Everything from `worldgen.json` of the crate `waterlemon-data`
#[derive(Debug, Deserialize)]
pub struct Parameters {
    pub settings: Settings,
    pub noise: BTreeMap<String, NoiseParameters>,
    pub density_function: BTreeMap<String, Function>,
    pub material_rule: BTreeMap<String, RuleEntry>,
    pub material_condition: BTreeMap<String, ConditionEntry>,
    pub biome: BTreeMap<String, Biome>,
    pub carver: BTreeMap<String, Carver>,
    pub feature: BTreeMap<String, Feature>,
    pub placed_feature: BTreeMap<String, Placed>,
    pub climate: ClimateTable,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub noise_router: Router,
    pub aquifers: Aquifers,
    /// The name of the rule for the blocks of the surface
    pub material_rule: String,
    pub noise: Heights,
    pub sea_level: i32,
    /// Climates in which the first players can start: some functions with the
    /// smallest and the largest wanted value
    pub spawn_target: Vec<Vec<(Function, [f32; 2])>>,
    pub default_block: String,
    pub default_fluid: String,
}

/// The functions that decide about the shape and the climate
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Router {
    /// Solid where it is above zero
    pub final_density: Function,
    pub chunk_surface_level: Function,
    pub temperature: Function,
    pub vegetation: Function,
    pub continents: Function,
    pub erosion: Function,
    pub depth: Function,
    pub ridges: Function,
}

/// The functions that decide where water and lava is below the surface
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aquifers {
    pub barrier: Function,
    pub fluid_level_floodedness: Function,
    pub fluid_level_spread: Function,
    pub lava: Function,
    pub exclusion: Function,
    pub surface_level: Function,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heights {
    pub min_y: i32,
    pub height: i32,
}

/// A noise like in the data
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NoiseEntry {
    base_amplitude: f64,
    base_octave: i32,
    octave_count: Option<usize>,
    #[serde(default)]
    amplitude_modifiers: Vec<f64>,
}

impl TryFrom<NoiseEntry> for NoiseParameters {
    type Error = WorldgenError;

    fn try_from(entry: NoiseEntry) -> Result<Self, WorldgenError> {
        let count = entry.octave_count.unwrap_or(1);
        let modifiers = if entry.amplitude_modifiers.is_empty() {
            vec![1.0; count.min(MAX_OCTAVES)]
        } else {
            entry.amplitude_modifiers
        };
        if modifiers.len() != count {
            return Err(WorldgenError::Invalid("a noise with other octaves"));
        }
        Ok(Self {
            base_amplitude: entry.base_amplitude,
            base_octave: entry.base_octave,
            modifiers,
        })
    }
}

impl Parameters {
    /// Reads them only once. An error means that the crate `waterlemon-data` is
    /// damaged.
    pub fn get() -> Result<&'static Self, &'static WorldgenError> {
        static PARAMETERS: LazyLock<Result<Parameters, WorldgenError>> =
            LazyLock::new(|| Ok(serde_json::from_str(waterlemon_data::WORLDGEN)?));
        PARAMETERS.as_ref()
    }
}
