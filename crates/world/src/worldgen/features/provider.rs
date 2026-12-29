//! Choose the block that is placed somewhere.

use serde::Deserialize;

use super::Site;
use super::area::Pos;
use super::blocks::{BlockSet, Side, State};
use super::predicate::Predicate;
use crate::BlockState;
use crate::worldgen::noise::{Noise, NoiseParameters};
use crate::worldgen::random::WorldRandom;
use crate::worldgen::values::{IntValue, Weighted, pick};

/// How far apart along x and z the values are that choose the possible states
const VARIETY_STEP: [i32; 2] = [54545, 34234];

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum StateProvider {
    Always(State),
    Depends(Box<Choice>),
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Choice {
    Weighted {
        entries: Vec<Weighted<State>>,
    },
    /// The first rule that applies
    RuleBased {
        rules: Vec<Rule>,
        fallback: Option<StateProvider>,
    },
    RandomizedInt {
        source: StateProvider,
        property: String,
        values: IntValue,
    },
    RandomBlock {
        blocks: BlockSet,
    },
    Rotated {
        state: StateProvider,
        direction: Side,
    },
    Noise(ByNoise),
    DualNoise(ByTwoNoises),
    NoiseThreshold(ByThreshold),
}

#[derive(Debug, Deserialize)]
pub struct ByNoise {
    #[serde(flatten)]
    noise: PlaceNoise,
    states: Vec<State>,
}

/// One noise chooses the states that are possible around a place, the other one
/// of these.
#[derive(Debug, Deserialize)]
#[serde(from = "TwoNoisesEntry")]
pub struct ByTwoNoises {
    noise: PlaceNoise,
    slow_noise: PlaceNoise,
    states: Vec<State>,
    /// The smallest and the largest number of possible states
    variety: [i32; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TwoNoisesEntry {
    noise: NoiseParameters,
    scale: f32,
    slow_noise: NoiseParameters,
    slow_scale: f32,
    seed: i64,
    states: Vec<State>,
    variety: [i32; 2],
}

impl From<TwoNoisesEntry> for ByTwoNoises {
    fn from(entry: TwoNoisesEntry) -> Self {
        Self {
            noise: PlaceNoise::new(&entry.noise, entry.scale, entry.seed),
            slow_noise: PlaceNoise::new(&entry.slow_noise, entry.slow_scale, entry.seed),
            states: entry.states,
            variety: entry.variety,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ByThreshold {
    #[serde(flatten)]
    noise: PlaceNoise,
    threshold: f32,
    high_chance: f32,
    default_state: State,
    low_states: Vec<State>,
    high_states: Vec<State>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    if_true: Predicate,
    then: StateProvider,
}

/// A noise that does not depend on the world
#[derive(Debug, Deserialize)]
#[serde(from = "PlaceNoiseEntry")]
pub struct PlaceNoise {
    noise: Noise,
    scale: f32,
}

#[derive(Deserialize)]
struct PlaceNoiseEntry {
    noise: NoiseParameters,
    scale: f32,
    seed: i64,
}

impl From<PlaceNoiseEntry> for PlaceNoise {
    fn from(entry: PlaceNoiseEntry) -> Self {
        Self::new(&entry.noise, entry.scale, entry.seed)
    }
}

impl PlaceNoise {
    fn new(parameters: &NoiseParameters, scale: f32, seed: i64) -> Self {
        Self {
            noise: parameters.create(&mut WorldRandom::legacy(seed)),
            scale,
        }
    }

    fn get(&self, pos: Pos) -> f32 {
        let scale = f64::from(self.scale);
        let [x, y, z] = pos.map(|value| f64::from(value) * scale);
        self.noise.get(x, y, z)
    }
}

/// The states share the values of a noise from -1 to 1.
fn by_noise(states: &[State], value: f32) -> Option<State> {
    let share = f32::midpoint(1.0, value).clamp(0.0, 0.9999);
    states.get((share * states.len() as f32) as usize).copied()
}

impl ByTwoNoises {
    fn choose(&self, pos: Pos) -> Option<State> {
        let share = (f64::from(self.slow_noise.get(pos)) + 1.0) / 2.0;
        let [min, max] = [self.variety[0], self.variety[1] + 1].map(f64::from);
        let count = (min + share.clamp(0.0, 1.0) * (max - min)) as i32;
        let [step_x, step_z] = VARIETY_STEP;
        let possible = (0..count).filter_map(|index| {
            let [x, y, z] = pos;
            let place = [x + index * step_x, y, z + index * step_z];
            by_noise(&self.states, self.slow_noise.get(place))
        });
        by_noise(&possible.collect::<Vec<_>>(), self.noise.get(pos))
    }
}

impl ByThreshold {
    fn choose(&self, random: &mut WorldRandom, pos: Pos) -> Option<State> {
        if self.noise.get(pos) < self.threshold {
            random_of(&self.low_states, random)
        } else if random.float() < self.high_chance {
            random_of(&self.high_states, random)
        } else {
            Some(self.default_state)
        }
    }
}

fn random_of(states: &[State], random: &mut WorldRandom) -> Option<State> {
    let index = random.below(i32::try_from(states.len()).ok()?);
    states.get(index as usize).copied()
}

impl StateProvider {
    /// The block for a place. `None` if there shall not be another one.
    pub fn choose(&self, site: &mut Site<'_>, pos: Pos) -> Option<BlockState> {
        match self {
            Self::Always(state) => Some(state.0),
            Self::Depends(choice) => choice.choose(site, pos),
        }
    }

    /// Like `choose`, but the place keeps its block if there is no other one.
    pub fn state(&self, site: &mut Site<'_>, pos: Pos) -> BlockState {
        self.choose(site, pos).unwrap_or_else(|| site.area.get(pos))
    }
}

impl Choice {
    fn choose(&self, site: &mut Site<'_>, pos: Pos) -> Option<BlockState> {
        let state = match self {
            Self::Weighted { entries } => pick(entries, &mut site.random).copied(),
            Self::RuleBased { rules, fallback } => {
                for rule in rules {
                    if rule.if_true.test(&site.area, pos)
                        && let Some(state) = rule.then.choose(site, pos)
                    {
                        return Some(state);
                    }
                }
                return fallback.as_ref()?.choose(site, pos);
            }
            Self::RandomizedInt {
                source,
                property,
                values,
            } => {
                let state = source.state(site, pos);
                if state.property(property).is_none() {
                    return Some(state);
                }
                let value = values.sample(&mut site.random).to_string();
                return Some(state.with(property, &value).unwrap_or(state));
            }
            Self::RandomBlock { blocks } => return blocks.random(&mut site.random),
            Self::Rotated { state, direction } => {
                let state = state.state(site, pos);
                return Some(turned(state, *direction));
            }
            Self::Noise(ByNoise { noise, states }) => by_noise(states, noise.get(pos)),
            Self::DualNoise(noises) => noises.choose(pos),
            Self::NoiseThreshold(choice) => choice.choose(&mut site.random, pos),
        };
        state.map(|state| state.0)
    }
}

/// Turns a block if it has a direction.
fn turned(state: BlockState, side: Side) -> BlockState {
    let axis = match side.0.offset() {
        [0, 0, _] => "z",
        [0, _, _] => "y",
        _ => "x",
    };
    let state = state.with("axis", axis).unwrap_or(state);
    state.with("facing", side.0.name()).unwrap_or(state)
}
