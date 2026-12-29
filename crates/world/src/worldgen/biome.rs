//! What the generator knows about the biomes.

use std::sync::LazyLock;

use serde::Deserialize;

use super::noise::Simplex;
use super::random::WorldRandom;

/// Noises that are the same in all worlds
static TEMPERATURE_NOISE: LazyLock<Simplex> =
    LazyLock::new(|| Simplex::new(&mut WorldRandom::legacy(1234)));
static FROZEN_NOISES: LazyLock<[(Simplex, f64, f32); 3]> = LazyLock::new(|| {
    let mut random = WorldRandom::legacy(3456);
    [(1.0, 0.142_857_15), (0.5, 0.285_714_3), (0.25, 0.571_428_6)]
        .map(|(frequency, amplitude)| (Simplex::new(&mut random), frequency, amplitude))
});
/// Also decides how many flowers grow at a place
pub static BIOME_NOISE: LazyLock<Simplex> =
    LazyLock::new(|| Simplex::new(&mut WorldRandom::legacy(2345)));

/// Snow falls at lower temperatures.
const RAIN_TEMPERATURE: f32 = 0.15;
/// It gets colder above this distance from the sea level.
const WARM_LAYERS: i32 = 17;

/// A biome like in the data
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Biome {
    temperature: f32,
    temperature_modifier: Option<TemperatureModifier>,
    pub has_precipitation: bool,
    pub carvers: Vec<String>,
    /// The names of the features of every step
    pub features: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TemperatureModifier {
    /// Parts of the sea are not frozen.
    Frozen,
}

impl Biome {
    pub fn temperature(&self, [x, y, z]: [i32; 3], sea_level: i32) -> f32 {
        let is_open_water = self.temperature_modifier.is_some() && is_open_water(x, z);
        let temperature = if is_open_water { 0.2 } else { self.temperature };
        let warm_level = sea_level + WARM_LAYERS;
        if y <= warm_level {
            return temperature;
        }
        // Vanilla divides them as numbers with 32 bits.
        let [x, z] = [x, z].map(|value| f64::from(value as f32 / 8.0));
        let noise = TEMPERATURE_NOISE.get(x, z) * 8.0;
        temperature - (noise + y as f32 - warm_level as f32) * 0.05 / 40.0
    }

    /// Whether it snows instead of raining
    pub fn is_cold(&self, block: [i32; 3], sea_level: i32) -> bool {
        self.temperature(block, sea_level) < RAIN_TEMPERATURE
    }
}

fn is_open_water(x: i32, z: i32) -> bool {
    let (x, z) = (f64::from(x), f64::from(z));
    let noises = FROZEN_NOISES.iter();
    let large = noises.fold(0.0, |sum, (noise, frequency, amplitude)| {
        sum + amplitude * noise.get(x * 0.05 * frequency, z * 0.05 * frequency)
    });
    let edges = f64::from(BIOME_NOISE.get(x * 0.2, z * 0.2));
    f64::from(large * 7.0) + edges < 0.3 && f64::from(BIOME_NOISE.get(x * 0.09, z * 0.09)) < 0.8
}
