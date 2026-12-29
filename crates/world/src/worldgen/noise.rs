//! The noises of vanilla: smooth random numbers in space.

use serde::Deserialize;

use super::parameters::NoiseEntry;
use super::random::WorldRandom;
use super::volume::Volume;

/// The second half of a noise uses slightly other coordinates.
const SECOND_FREQUENCY: f64 = 1.018_126_888_217_522_7;
/// The standard deviation of Perlin noise
const PERLIN_DEVIATION: f64 = 0.270_224_783_124_521_1;
/// The coordinates repeat after this many blocks.
const PERIOD: f64 = 33_554_432.0;

/// The directions in which the noise can grow at a corner
#[rustfmt::skip]
const GRADIENTS: [[f32; 3]; 16] = [
    [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0], [1.0, 0.0, -1.0], [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0], [0.0, -1.0, 1.0], [0.0, 1.0, -1.0], [0.0, -1.0, -1.0],
    [1.0, 1.0, 0.0], [0.0, -1.0, 1.0], [-1.0, 1.0, 0.0], [0.0, -1.0, -1.0],
];

/// What a noise is made of. It is not the noise of a certain world yet.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "NoiseEntry")]
pub struct NoiseParameters {
    pub base_amplitude: f64,
    /// The octave with the largest waves. Every other one has waves of half the
    /// length and height.
    pub base_octave: i32,
    /// How strong every octave is
    pub modifiers: Vec<f64>,
}

/// A sum of Perlin noises
#[derive(Debug, Clone)]
pub struct Noise {
    layers: Vec<Layer>,
}

#[derive(Debug, Clone)]
struct Layer {
    noise: Perlin,
    frequency: f64,
    amplitude: f32,
}

/// Perlin noise with waves of the length of a block
#[derive(Debug, Clone)]
struct Perlin {
    offset: [f64; 3],
    order: [u8; 256],
    /// Makes steps of this height, so that cliffs appear.
    smear: Option<f64>,
}

/// The three noises that decide about the shape of hills and overhangs
#[derive(Debug, Clone)]
pub struct BlendedNoise {
    pub low: Noise,
    pub high: Noise,
    /// Chooses between the other ones
    pub main: Noise,
}

impl NoiseParameters {
    /// Creates the noise of a world.
    pub fn create(&self, random: &mut WorldRandom) -> Noise {
        let count = self.modifiers.len() as i32;
        let mut frequency = 2.0_f64.powi(self.base_octave);
        let mut amplitude = self.base_amplitude;
        amplitude *= 0.5_f64.powi(1 - count) / (0.5_f64.powi(-count) - 1.0);
        let mut octaves = Vec::new();
        for (octave, modifier) in (self.base_octave..).zip(&self.modifiers) {
            if *modifier != 0.0 {
                octaves.push((octave, frequency, amplitude * modifier));
            }
            frequency *= 2.0;
            amplitude *= 0.5;
        }

        let amplitudes = || octaves.iter().map(|(_, _, amplitude)| amplitude.abs());
        let square = |amplitude: f64| {
            let deviation = PERLIN_DEVIATION * amplitude;
            deviation * deviation
        };
        // An empty sum is -0.0 in Rust.
        let deviation = amplitudes().map(square).fold(0.0, |a, b| a + b).sqrt();
        let target = java_sum(amplitudes()) * (1.0 / 3.0);
        let factor = if deviation == 0.0 {
            0.0
        } else {
            target / (deviation * 2.0_f64.sqrt())
        };

        let [first, second] = [(); 2].map(|()| random.fork_positional());
        let layers = octaves.iter().flat_map(|(octave, frequency, amplitude)| {
            let name = format!("octave_{octave}");
            [(first, 1.0), (second, SECOND_FREQUENCY)].map(|(source, scale)| Layer {
                noise: Perlin::new(&mut source.for_name(&name), None),
                frequency: frequency * scale,
                amplitude: (factor * amplitude) as f32,
            })
        });
        Noise {
            layers: layers.collect(),
        }
    }
}

/// Java adds the rounding errors to the sum of a stream.
fn java_sum(numbers: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut error) = (0.0, 0.0);
    for number in numbers {
        let corrected = number - error;
        let new = sum + corrected;
        error = (new - sum) - corrected;
        sum = new;
    }
    sum - error
}

impl BlendedNoise {
    /// `y_scale` is the scale of the height, `y_factor` how much less it is for
    /// the noise that chooses.
    pub fn create(random: &mut WorldRandom, y_scale: f64, y_factor: f64, smear: f64) -> Self {
        let smear = y_scale * smear;
        let limit = f64::from(0.999_984_74_f32);
        Self {
            low: Noise::smeared(random, 16, smear, limit),
            high: Noise::smeared(random, 16, smear, limit),
            main: Noise::smeared(random, 8, smear / y_factor, 12.75),
        }
    }
}

impl Noise {
    /// Starts with the smallest waves.
    fn smeared(random: &mut WorldRandom, octaves: i32, smear: f64, amplitude: f64) -> Self {
        let mut frequency = 1.0;
        let mut amplitude = amplitude / (2.0_f64.powi(octaves) - 1.0);
        let layers = (0..octaves).map(|_| {
            let layer = Layer {
                noise: Perlin::new(random, Some(smear * frequency)),
                frequency,
                amplitude: amplitude as f32,
            };
            frequency /= 2.0;
            amplitude *= 2.0;
            layer
        });
        Self {
            layers: layers.collect(),
        }
    }

    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        self.layers.iter().fold(0.0, |sum, layer| {
            let [x, y, z] = [x, y, z].map(|value| value * layer.frequency);
            sum + layer.amplitude * layer.noise.get(x, y, z)
        })
    }

    /// Adds the noise to values for all points of a volume. The last digits can
    /// be other ones than those of [`Self::get`], also in vanilla.
    pub fn add_to(
        &self,
        values: &mut [f32],
        volume: &Volume,
        xz_scale: f64,
        y_scale: f64,
        amplitude: f32,
    ) {
        for layer in &self.layers {
            let (xz_scale, y_scale) = (xz_scale * layer.frequency, y_scale * layer.frequency);
            let amplitude = amplitude * layer.amplitude;
            layer
                .noise
                .add_to(values, volume, xz_scale, y_scale, amplitude);
        }
    }
}

impl Perlin {
    fn new(random: &mut WorldRandom, smear: Option<f64>) -> Self {
        let offset = [(); 3].map(|()| random.double() * 256.0);
        let mut order: [u8; 256] = std::array::from_fn(|index| index as u8);
        for index in 0..256 {
            let other = random.below(256 - index) + index;
            order.swap(index as usize, other as usize);
        }
        Self {
            offset,
            order,
            smear,
        }
    }

    fn permute(&self, value: i32) -> i32 {
        self.order[(value & 0xff) as usize].into()
    }

    fn gradient(&self, value: i32) -> &'static [f32; 3] {
        &GRADIENTS[(self.permute(value) & 15) as usize]
    }

    /// The corner of the cube below a coordinate, and the distance from it
    fn split(&self, axis: usize, value: f64) -> (i32, f64) {
        let value = wrap(value) + self.offset[axis];
        let floor = value.floor();
        (floor as i32, value - floor)
    }

    /// Moves a height down to the next step.
    fn smeared(&self, y: f64, relative: f64) -> f32 {
        let Some(smear) = self.smear else {
            return relative as f32;
        };
        let limit = if y >= 0.0 && y < relative {
            y
        } else {
            relative
        };
        let steps = (limit / smear + f64::from(1.0e-7_f32)).floor();
        (relative - steps * smear) as f32
    }

    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let (floor_x, relative_x) = self.split(0, x);
        let (floor_y, relative_y) = self.split(1, y);
        let (floor_z, relative_z) = self.split(2, z);
        let (dx, dy, dz) = (
            relative_x as f32,
            self.smeared(y, relative_y),
            relative_z as f32,
        );
        let corner = |x: i32, y: i32, z: i32| {
            let hash = self.permute(self.permute(floor_x + x) + floor_y + y);
            let [gx, gy, gz] = self.gradient(hash + floor_z + z);
            gx * (dx - x as f32) + gy * (dy - y as f32) + gz * (dz - z as f32)
        };
        let corners = [
            [corner(0, 0, 0), corner(1, 0, 0)],
            [corner(0, 1, 0), corner(1, 1, 0)],
            [corner(0, 0, 1), corner(1, 0, 1)],
            [corner(0, 1, 1), corner(1, 1, 1)],
        ];
        mix_corners(
            smooth(dx),
            smooth(relative_y as f32),
            smooth(relative_z as f32),
            corners,
        )
    }

    fn add_to(
        &self,
        values: &mut [f32],
        volume: &Volume,
        xz_scale: f64,
        y_scale: f64,
        amplitude: f32,
    ) {
        let mut values = values.iter_mut();
        for z in volume.axis(2) {
            let (floor_z, relative_z) = self.split(2, f64::from(z) * xz_scale);
            let dz = relative_z as f32;
            let smooth_z = smooth(dz);
            for x in volume.axis(0) {
                let (floor_x, relative_x) = self.split(0, f64::from(x) * xz_scale);
                let dx = relative_x as f32;
                let smooth_x = smooth(dx);
                let hash_x = [self.permute(floor_x), self.permute(floor_x + 1)];
                // For every corner the part that does not depend on the height,
                // and how much a height changes it
                let mut corners = [[(0.0, 0.0); 2]; 4];
                let mut last_floor = None;
                for (y, value) in volume.axis(1).zip(&mut values) {
                    let y = f64::from(y) * y_scale;
                    let (floor_y, relative_y) = self.split(1, y);
                    if last_floor != Some(floor_y) {
                        for (index, corners) in corners.iter_mut().enumerate() {
                            let (up, back) = ((index & 1) as i32, (index >> 1) as i32);
                            for (side, corner) in corners.iter_mut().enumerate() {
                                let hash = self.permute(hash_x[side] + floor_y + up);
                                let [gx, gy, gz] = self.gradient(hash + floor_z + back);
                                let flat = gx * (dx - side as f32) + gz * (dz - back as f32);
                                *corner = (flat, *gy);
                            }
                        }
                        last_floor = Some(floor_y);
                    }
                    let dy = self.smeared(y, relative_y);
                    let mut heights = [[0.0; 2]; 4];
                    for (index, heights) in heights.iter_mut().enumerate() {
                        let dy = dy - (index & 1) as f32;
                        *heights = corners[index].map(|(flat, slope)| flat + slope * dy);
                    }
                    let smooth_y = smooth(relative_y as f32);
                    *value += amplitude * mix_corners(smooth_x, smooth_y, smooth_z, heights);
                }
            }
        }
    }
}

/// The shares with which triangles are skewed into squares, and back
const SKEW: f64 = 0.366_025_403_784_438_6;
const UNSKEW: f64 = 0.211_324_865_405_187_13;

/// Simplex noise in a plane. Vanilla uses it for temperatures.
#[derive(Debug, Clone)]
pub struct Simplex(Perlin);

impl Simplex {
    pub fn new(random: &mut WorldRandom) -> Self {
        // The offset is not used, but its random numbers are.
        Self(Perlin::new(random, None))
    }

    pub fn get(&self, x: f64, z: f64) -> f32 {
        let skew = (x + z) * SKEW;
        let (corner_x, corner_z) = ((x + skew).floor() as i32, (z + skew).floor() as i32);
        let unskew = f64::from(corner_x.wrapping_add(corner_z)) * UNSKEW;
        let x0 = x - (f64::from(corner_x) - unskew);
        let z0 = z - (f64::from(corner_z) - unskew);
        let (step_x, step_z) = if x0 > z0 { (1, 0) } else { (0, 1) };
        let x1 = x0 - f64::from(step_x) + UNSKEW;
        let z1 = z0 - f64::from(step_z) + UNSKEW;
        let x2 = x0 - 1.0 + 2.0 * UNSKEW;
        let z2 = z0 - 1.0 + 2.0 * UNSKEW;
        let (corner_x, corner_z) = (corner_x & 255, corner_z & 255);
        let corner = |step_x, step_z, x: f64, z: f64| {
            let hash = corner_x + step_x + self.0.permute(corner_z + step_z);
            let strength = 0.5 - x * x - z * z;
            if strength < 0.0 {
                return 0.0;
            }
            let [gx, gy, _] = GRADIENTS[self.0.permute(hash) as usize % 12];
            let strength = strength * strength;
            strength * strength * (f64::from(gx) * x + f64::from(gy) * z)
        };
        let sum = corner(0, 0, x0, z0) + corner(step_x, step_z, x1, z1) + corner(1, 1, x2, z2);
        (70.0 * sum) as f32
    }
}

/// Keeps coordinates in a range in which they are precise.
fn wrap(value: f64) -> f64 {
    let half = (PERIOD / 2.0).next_down();
    if (-half..half).contains(&value) {
        value
    } else {
        value - (value / PERIOD + 0.5).floor() * PERIOD
    }
}

fn smooth(value: f32) -> f32 {
    value * value * value * (value * (value * 6.0 - 15.0) + 10.0)
}

pub fn mix(share: f32, from: f32, to: f32) -> f32 {
    from + share * (to - from)
}

/// Interpolates between the corners of a cube. The pairs lie along x, then come
/// y and z.
fn mix_corners(x: f32, y: f32, z: f32, corners: [[f32; 2]; 4]) -> f32 {
    let [a, b, c, d] = corners.map(|[from, to]| mix(x, from, to));
    mix(z, mix(y, a, b), mix(y, c, d))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const POINTS: [[f64; 3]; 7] = [
        [0.0, 0.0, 0.0],
        [0.5, 1.25, -0.75],
        [100.3, -60.7, 2000.1],
        [-12_345.678, 64.0, 98_765.4],
        [3.0e7, -64.0, -3.0e7],
        [1.7e7, 319.0, -1.7e7],
        [-0.001, -0.001, -0.001],
    ];
    const VOLUMES: [Volume; 2] = [
        Volume {
            size: [3, 5, 2],
            min: [-7, -61, 33],
            step: [4, 8, 4],
        },
        Volume {
            size: [2, 6, 3],
            min: [29_999_000, 60, -1_234_567],
            step: [1, 1, 1],
        },
    ];

    fn perlin(mut random: WorldRandom) -> Noise {
        let layer = Layer {
            noise: Perlin::new(&mut random, None),
            frequency: 1.0,
            amplitude: 1.0,
        };
        Noise {
            layers: vec![layer],
        }
    }

    /// Checks all recorded lines about a noise. They are named like
    /// `normal 7`, `normal-volume0 7` and so on.
    fn check(name: &str, parameters: &str, noise: &Noise) {
        let recorded = |name: &str| -> Vec<String> {
            let start = format!("{name} {parameters} ");
            let mut lines = include_str!("data/noise.txt").lines();
            let line = lines.find_map(|line| line.strip_prefix(&start));
            let values = line.unwrap_or_else(|| panic!("nothing about {start}"));
            values.split(' ').map(Into::into).collect()
        };
        let bits = |value: f32| format!("{:x}", value.to_bits());

        let values = POINTS.map(|[x, y, z]| [noise.get(x, y, z), noise.get(x, 0.0, z)]);
        let values: Vec<_> = values.into_iter().flatten().map(bits).collect();
        assert_eq!(values, recorded(name), "{name} {parameters}");
        for (index, volume) in VOLUMES.iter().enumerate() {
            let mut values = vec![0.5; volume.len()];
            noise.add_to(&mut values, volume, 1.0, 0.67, 1.5);
            let values: Vec<_> = values.into_iter().map(bits).collect();
            let name = format!("{name}-volume{index}");
            assert_eq!(values, recorded(&name), "{name} {parameters}");
        }
    }

    #[test]
    fn perlin_noise_is_that_of_vanilla() {
        check("perlin", "1", &perlin(WorldRandom::modern(1)));
        check("perlin-legacy", "1", &perlin(WorldRandom::legacy(1)));
    }

    #[test]
    fn blended_noise_is_that_of_vanilla() {
        let mut random = WorldRandom::modern(5);
        let noise = BlendedNoise::create(&mut random, 684.412 * 0.125, 160.0, 8.0);
        check("blended-min", "5", &noise.low);
        check("blended-max", "5", &noise.high);
        check("blended-main", "5", &noise.main);
    }
}
