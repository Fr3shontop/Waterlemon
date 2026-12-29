//! Functions that give a number for every place, like how solid it is.
//!
//! The data of vanilla describes them as trees. Vanilla calculates most of them
//! for many points at once and remembers some results. Both can change the last
//! digits of a number, so this does it in the same way.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;

use super::WorldgenError;
use super::noise::{BlendedNoise, Noise, NoiseParameters, mix};
use super::random::PositionalRandom;
use super::volume::Volume;

/// The scale of the noise that shapes hills, at `xz_scale` 1
const BLENDED_SCALE: f64 = 684.412;
/// Shifted noises have waves that are four times as long.
const SHIFT_SCALE: f64 = 0.25;

const X: u8 = 1;
const Y: u8 = 2;
const Z: u8 = 4;

/// A function like in the data: a number, the name of another function or an
/// operation.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Function {
    Constant(f32),
    Named(String),
    Operation(Box<Operation>),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Add {
        left: Function,
        right: Function,
    },
    Sub {
        left: Function,
        right: Function,
    },
    Mul {
        left: Function,
        right: Function,
    },
    Div {
        left: Function,
        right: Function,
    },
    Min {
        left: Function,
        right: Function,
    },
    Max {
        left: Function,
        right: Function,
    },
    Abs {
        input: Function,
    },
    Square {
        input: Function,
    },
    Cube {
        input: Function,
    },
    HalfNegative {
        input: Function,
    },
    QuarterNegative {
        input: Function,
    },
    Negate {
        input: Function,
    },
    Squeeze {
        input: Function,
    },
    Clamp {
        input: Function,
        min: f32,
        max: f32,
    },
    Lerp {
        alpha: Function,
        first: Function,
        second: Function,
    },
    RangeChoice {
        input: Function,
        min_inclusive: f32,
        max_exclusive: f32,
        when_in_range: Function,
        when_out_of_range: Function,
    },
    IntervalSelect {
        input: Function,
        thresholds: Vec<f32>,
        functions: Vec<Function>,
    },
    Gradient {
        axis: Axis,
        from_coordinate: i32,
        from_value: f32,
        to_coordinate: i32,
        to_value: f32,
    },
    Noise {
        noise: String,
        xz_scale: f64,
        y_scale: f64,
        shift_x: Option<Function>,
        shift_z: Option<Function>,
    },
    ShiftA {
        noise: String,
    },
    ShiftB {
        noise: String,
    },
    OldBlendedNoise {
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    },
    Spline {
        spline: SplineParameters,
    },
    Interpolated {
        input: Function,
        cell_size_xz: i32,
        cell_size_y: i32,
    },
    FindTopSurface {
        density: Function,
        upper_bound: Function,
        lower_bound: i32,
        cell_height: i32,
    },
    /// The result is remembered.
    Cache {
        input: Function,
    },
    /// The next three connect new chunks with those of old versions, which this
    /// server does not load.
    BlendAlpha,
    BlendOffset,
    BlendDensity {
        input: Function,
    },
    /// Makes room for structures.
    Beardifier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum SplineParameters {
    Constant(f32),
    Points {
        coordinate: String,
        points: Vec<SplinePoint>,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplinePoint {
    location: f32,
    value: SplineParameters,
    derivative: f32,
}

/// The position of a function in [`Functions`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FunctionId(usize);

/// The functions of a world with a certain seed
#[derive(Debug)]
pub struct Functions {
    nodes: Vec<Node>,
    cache_count: usize,
}

#[derive(Debug)]
enum Node {
    Constant(f32),
    Unary(Unary, FunctionId),
    Binary(Binary, FunctionId, FunctionId),
    Clamp {
        input: FunctionId,
        min: f32,
        max: f32,
    },
    Lerp {
        alpha: FunctionId,
        first: FunctionId,
        second: FunctionId,
    },
    RangeChoice {
        input: FunctionId,
        min: f32,
        max: f32,
        inside: FunctionId,
        outside: FunctionId,
    },
    IntervalSelect {
        input: FunctionId,
        thresholds: Vec<f32>,
        functions: Vec<FunctionId>,
    },
    /// Grows between two coordinates and stays the same outside of them.
    Gradient {
        axis: Axis,
        from: i32,
        ends: (i32, i32),
        value: f32,
        factor: f32,
    },
    Noise {
        noise: Noise,
        xz_scale: f64,
        y_scale: f64,
    },
    ShiftedNoise {
        noise: Noise,
        xz_scale: f64,
        y_scale: f64,
        shift_x: FunctionId,
        shift_z: FunctionId,
    },
    /// A noise in which z takes the place of x and x that of y.
    TransposedNoise(Noise),
    Spline {
        spline: Spline,
        coordinates: Vec<FunctionId>,
    },
    Interpolated {
        input: FunctionId,
        size_xz: i32,
        size_y: i32,
    },
    FindTopSurface {
        density: FunctionId,
        upper_bound: FunctionId,
        lower_bound: i32,
        cell_height: i32,
    },
    Cache {
        cell: usize,
        input: FunctionId,
    },
    /// The input does not depend on these axes. It is calculated only once.
    Slice {
        axes: u8,
        input: FunctionId,
    },
}

#[derive(Debug, Clone, Copy)]
enum Unary {
    Abs,
    Square,
    Cube,
    /// Multiplies numbers below zero.
    Negative(f32),
    Squeeze,
    Add(f32),
    Mul(f32),
}

#[derive(Debug, Clone, Copy)]
enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
}

/// A curve through points, whose heights can be curves again
#[derive(Debug)]
enum Spline {
    Constant(f32),
    Points {
        /// The position in the list of coordinates
        coordinate: usize,
        locations: Vec<f32>,
        derivatives: Vec<f32>,
        values: Vec<Self>,
    },
}

impl Unary {
    fn apply(self, value: f32) -> f32 {
        match self {
            Self::Abs => value.abs(),
            Self::Square => value * value,
            Self::Cube => value * value * value,
            Self::Negative(factor) => {
                if value > 0.0 {
                    value
                } else {
                    value * factor
                }
            }
            Self::Squeeze => {
                let value = value.clamp(-1.0, 1.0);
                value / 2.0 - value * value * value / 24.0
            }
            Self::Add(number) => value + number,
            Self::Mul(number) => value * number,
        }
    }
}

impl Binary {
    fn apply(self, left: f32, right: f32) -> f32 {
        match self {
            Self::Add => left + right,
            Self::Sub => left - right,
            Self::Mul => left * right,
            Self::Div => left / right,
            Self::Min => {
                if right < left {
                    right
                } else {
                    left
                }
            }
            Self::Max => {
                if right > left {
                    right
                } else {
                    left
                }
            }
        }
    }
}

fn lerp(alpha: f32, first: f32, second: f32) -> f32 {
    if alpha == 0.0 {
        first
    } else if alpha == 1.0 {
        second
    } else {
        mix(alpha, first, second)
    }
}

/// Turns descriptions into [`Functions`] for the seed of a world.
pub struct Compiler<'a> {
    named: &'a BTreeMap<String, Function>,
    noises: &'a BTreeMap<String, NoiseParameters>,
    random: PositionalRandom,
    nodes: Vec<Node>,
    /// The caches by the description of what they remember
    caches: HashMap<String, FunctionId>,
}

impl<'a> Compiler<'a> {
    pub fn new(
        named: &'a BTreeMap<String, Function>,
        noises: &'a BTreeMap<String, NoiseParameters>,
        random: PositionalRandom,
    ) -> Self {
        Self {
            named,
            noises,
            random,
            nodes: Vec::new(),
            caches: HashMap::new(),
        }
    }

    pub fn finish(self) -> Functions {
        Functions {
            cache_count: self.caches.len(),
            nodes: self.nodes,
        }
    }

    pub fn compile(&mut self, function: &Function) -> Result<FunctionId, WorldgenError> {
        self.compile_for(function, X | Y | Z)
    }

    /// `needed` are the axes on which the function that uses this one depends.
    fn compile_for(
        &mut self,
        function: &Function,
        needed: u8,
    ) -> Result<FunctionId, WorldgenError> {
        let operation = match function {
            Function::Constant(value) => return Ok(self.push(Node::Constant(*value))),
            Function::Named(name) => return self.compile_for(self.find(name)?, needed),
            Function::Operation(operation) => &**operation,
        };
        match operation {
            Operation::BlendDensity { input } => return self.compile_for(input, needed),
            Operation::BlendAlpha => return Ok(self.push(Node::Constant(1.0))),
            Operation::BlendOffset | Operation::Beardifier => {
                return Ok(self.push(Node::Constant(0.0)));
            }
            _ => {}
        }
        let axes = self.axes(function)?;
        let node = self.node(operation, axes)?;
        let unused = needed & !axes;
        Ok(
            if unused == 0 || matches!(self.nodes[node.0], Node::Gradient { .. }) {
                node
            } else {
                self.push(Node::Slice {
                    axes: unused,
                    input: node,
                })
            },
        )
    }

    fn push(&mut self, node: Node) -> FunctionId {
        self.nodes.push(node);
        FunctionId(self.nodes.len() - 1)
    }

    fn find(&self, name: &str) -> Result<&'a Function, WorldgenError> {
        self.named
            .get(name)
            .ok_or_else(|| WorldgenError::Missing(format!("density function {name}")))
    }

    fn noise(&self, name: &str) -> Result<Noise, WorldgenError> {
        create_noise(self.noises, self.random, name)
    }

    /// The axes on which a function depends
    fn axes(&self, function: &Function) -> Result<u8, WorldgenError> {
        let all = |functions: &[&Function]| {
            functions
                .iter()
                .try_fold(0, |axes, function| Ok(axes | self.axes(function)?))
        };
        let operation = match function {
            Function::Constant(_) => return Ok(0),
            Function::Named(name) => return self.axes(self.find(name)?),
            Function::Operation(operation) => &**operation,
        };
        match operation {
            Operation::Add { left, right }
            | Operation::Sub { left, right }
            | Operation::Mul { left, right }
            | Operation::Div { left, right }
            | Operation::Min { left, right }
            | Operation::Max { left, right } => all(&[left, right]),
            Operation::Abs { input }
            | Operation::Square { input }
            | Operation::Cube { input }
            | Operation::HalfNegative { input }
            | Operation::QuarterNegative { input }
            | Operation::Negate { input }
            | Operation::Squeeze { input }
            | Operation::Clamp { input, .. }
            | Operation::Interpolated { input, .. }
            | Operation::BlendDensity { input }
            | Operation::Cache { input } => self.axes(input),
            Operation::Lerp {
                alpha,
                first,
                second,
            } => all(&[alpha, first, second]),
            Operation::RangeChoice {
                input,
                when_in_range,
                when_out_of_range,
                ..
            } => all(&[input, when_in_range, when_out_of_range]),
            Operation::IntervalSelect {
                input, functions, ..
            } => {
                let functions: Vec<_> = functions.iter().chain([input]).collect();
                all(&functions)
            }
            Operation::Gradient { axis, .. } => Ok(match axis {
                Axis::X => X,
                Axis::Y => Y,
                Axis::Z => Z,
            }),
            Operation::Noise {
                xz_scale,
                y_scale,
                shift_x,
                shift_z,
                ..
            } => {
                let mut axes = 0;
                if *xz_scale != 0.0 {
                    axes |= X | Z;
                }
                if *y_scale != 0.0 {
                    axes |= Y;
                }
                for shift in [shift_x, shift_z].into_iter().flatten() {
                    axes |= self.axes(shift)?;
                }
                Ok(axes)
            }
            Operation::ShiftA { .. }
            | Operation::ShiftB { .. }
            | Operation::BlendAlpha
            | Operation::BlendOffset => Ok(X | Z),
            Operation::OldBlendedNoise { .. } | Operation::Beardifier => Ok(X | Y | Z),
            Operation::Spline { spline } => self.spline_axes(spline),
            Operation::FindTopSurface {
                density,
                upper_bound,
                ..
            } => Ok(all(&[density, upper_bound])? & !Y),
        }
    }

    fn spline_axes(&self, spline: &SplineParameters) -> Result<u8, WorldgenError> {
        match spline {
            SplineParameters::Constant(_) => Ok(0),
            SplineParameters::Points { coordinate, points } => {
                let start = self.axes(self.find(coordinate)?)?;
                points.iter().try_fold(start, |axes, point| {
                    Ok(axes | self.spline_axes(&point.value)?)
                })
            }
        }
    }

    fn node(&mut self, operation: &Operation, axes: u8) -> Result<FunctionId, WorldgenError> {
        let node = match operation {
            Operation::Add { left, right } => match (left, right) {
                (Function::Constant(number), input) | (input, Function::Constant(number)) => {
                    Node::Unary(Unary::Add(*number), self.compile_for(input, axes)?)
                }
                _ => self.binary(Binary::Add, left, right, axes)?,
            },
            Operation::Sub { left, right } => match right {
                Function::Constant(number) => {
                    Node::Unary(Unary::Add(-number), self.compile_for(left, axes)?)
                }
                _ => self.binary(Binary::Sub, left, right, axes)?,
            },
            Operation::Mul { left, right } => match (left, right) {
                (Function::Constant(number), input) | (input, Function::Constant(number)) => {
                    Node::Unary(Unary::Mul(*number), self.compile_for(input, axes)?)
                }
                _ => self.binary(Binary::Mul, left, right, axes)?,
            },
            Operation::Div { left, right } => match right {
                Function::Constant(number) => {
                    Node::Unary(Unary::Mul(1.0 / number), self.compile_for(left, axes)?)
                }
                _ => self.binary(Binary::Div, left, right, axes)?,
            },
            Operation::Min { left, right } => self.binary(Binary::Min, left, right, axes)?,
            Operation::Max { left, right } => self.binary(Binary::Max, left, right, axes)?,
            Operation::Abs { input } => Node::Unary(Unary::Abs, self.compile_for(input, axes)?),
            Operation::Square { input } => {
                Node::Unary(Unary::Square, self.compile_for(input, axes)?)
            }
            Operation::Cube { input } => Node::Unary(Unary::Cube, self.compile_for(input, axes)?),
            Operation::HalfNegative { input } => {
                Node::Unary(Unary::Negative(0.5), self.compile_for(input, axes)?)
            }
            Operation::QuarterNegative { input } => {
                Node::Unary(Unary::Negative(0.25), self.compile_for(input, axes)?)
            }
            Operation::Negate { input } => {
                Node::Unary(Unary::Mul(-1.0), self.compile_for(input, axes)?)
            }
            Operation::Squeeze { input } => {
                Node::Unary(Unary::Squeeze, self.compile_for(input, axes)?)
            }
            Operation::Clamp { input, min, max } => Node::Clamp {
                input: self.compile_for(input, axes)?,
                min: *min,
                max: *max,
            },
            Operation::Lerp {
                alpha,
                first,
                second,
            } => Node::Lerp {
                alpha: self.compile_for(alpha, axes)?,
                first: self.compile_for(first, axes)?,
                second: self.compile_for(second, axes)?,
            },
            Operation::RangeChoice {
                input,
                min_inclusive,
                max_exclusive,
                when_in_range,
                when_out_of_range,
            } => Node::RangeChoice {
                input: self.compile_for(input, axes)?,
                min: *min_inclusive,
                max: *max_exclusive,
                inside: self.compile_for(when_in_range, axes)?,
                outside: self.compile_for(when_out_of_range, axes)?,
            },
            Operation::IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                if functions.len() != thresholds.len() + 1 {
                    return Err(WorldgenError::Invalid("the thresholds do not fit"));
                }
                Node::IntervalSelect {
                    input: self.compile_for(input, axes)?,
                    thresholds: thresholds.clone(),
                    functions: functions
                        .iter()
                        .map(|function| self.compile_for(function, axes))
                        .collect::<Result<_, _>>()?,
                }
            }
            Operation::Gradient {
                axis,
                from_coordinate: from,
                from_value,
                to_coordinate: to,
                to_value,
            } => Node::Gradient {
                axis: *axis,
                from: *from,
                ends: (*from.min(to), *from.max(to)),
                value: *from_value,
                factor: (to_value - from_value) / (to - from) as f32,
            },
            Operation::Noise {
                noise,
                xz_scale,
                y_scale,
                shift_x,
                shift_z,
            } => {
                let (noise, xz_scale, y_scale) = (self.noise(noise)?, *xz_scale, *y_scale);
                match (shift_x, shift_z) {
                    (None, None) => Node::Noise {
                        noise,
                        xz_scale,
                        y_scale,
                    },
                    (Some(shift_x), Some(shift_z)) => Node::ShiftedNoise {
                        noise,
                        xz_scale,
                        y_scale,
                        shift_x: self.compile_for(shift_x, axes)?,
                        shift_z: self.compile_for(shift_z, axes)?,
                    },
                    _ => return Err(WorldgenError::Invalid("a noise with one shift")),
                }
            }
            Operation::ShiftA { noise } => {
                let input = self.noise(noise)?;
                let input = self.push(Node::Noise {
                    noise: input,
                    xz_scale: SHIFT_SCALE,
                    y_scale: 0.0,
                });
                Node::Unary(Unary::Mul(1.0 / SHIFT_SCALE as f32), input)
            }
            Operation::ShiftB { noise } => Node::TransposedNoise(self.noise(noise)?),
            Operation::OldBlendedNoise {
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear_scale_multiplier,
            } => {
                let mut random = self.random.for_name("minecraft:terrain");
                let (xz_scale, y_scale) = (xz_scale * BLENDED_SCALE, y_scale * BLENDED_SCALE);
                let smear = *smear_scale_multiplier;
                let noise = BlendedNoise::create(&mut random, y_scale, *y_factor, smear);
                let mut push = |noise, xz_scale, y_scale| {
                    self.push(Node::Noise {
                        noise,
                        xz_scale,
                        y_scale,
                    })
                };
                let first = push(noise.low, xz_scale, y_scale);
                let second = push(noise.high, xz_scale, y_scale);
                let main = push(noise.main, xz_scale / xz_factor, y_scale / y_factor);
                let main = self.push(Node::Unary(Unary::Add(0.5), main));
                let alpha = self.push(Node::Clamp {
                    input: main,
                    min: 0.0,
                    max: 1.0,
                });
                Node::Lerp {
                    alpha,
                    first,
                    second,
                }
            }
            Operation::Spline { spline } => {
                let mut names = Vec::new();
                let spline = self.spline(spline, &mut names)?;
                let coordinates = names.iter().map(|name| {
                    let function = self.find(name)?;
                    self.compile_for(function, axes)
                });
                Node::Spline {
                    spline,
                    coordinates: coordinates.collect::<Result<_, _>>()?,
                }
            }
            Operation::Interpolated {
                input,
                cell_size_xz,
                cell_size_y,
            } => Node::Interpolated {
                input: self.compile_for(input, axes)?,
                size_xz: *cell_size_xz,
                size_y: *cell_size_y,
            },
            Operation::FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => {
                let surface = Node::FindTopSurface {
                    density: self.compile_for(density, axes)?,
                    upper_bound: self.compile_for(upper_bound, axes)?,
                    lower_bound: *lower_bound,
                    cell_height: *cell_height,
                };
                // There is one surface for every column, no matter how high the
                // volume is.
                Node::Slice {
                    axes: Y,
                    input: self.push(surface),
                }
            }
            Operation::Cache { input } => {
                let description = format!("{input:?}");
                if let Some(known) = self.caches.get(&description) {
                    return Ok(*known);
                }
                let input = self.compile(input)?;
                let node = self.push(Node::Cache {
                    cell: self.caches.len(),
                    input,
                });
                self.caches.insert(description, node);
                return Ok(node);
            }
            Operation::BlendAlpha
            | Operation::BlendOffset
            | Operation::BlendDensity { .. }
            | Operation::Beardifier => {
                return Err(WorldgenError::Invalid("a function in the wrong place"));
            }
        };
        Ok(self.push(node))
    }

    fn binary(
        &mut self,
        operation: Binary,
        left: &Function,
        right: &Function,
        axes: u8,
    ) -> Result<Node, WorldgenError> {
        let left = self.compile_for(left, axes)?;
        let right = self.compile_for(right, axes)?;
        Ok(Node::Binary(operation, left, right))
    }

    /// Collects the names of the coordinates and replaces them with numbers.
    fn spline(
        &self,
        spline: &SplineParameters,
        names: &mut Vec<String>,
    ) -> Result<Spline, WorldgenError> {
        Ok(match spline {
            SplineParameters::Constant(value) => Spline::Constant(*value),
            SplineParameters::Points { coordinate, points } => {
                if points.is_empty() {
                    return Err(WorldgenError::Invalid("a curve without points"));
                }
                let known = names.iter().position(|name| name == coordinate);
                let coordinate = known.unwrap_or_else(|| {
                    names.push(coordinate.clone());
                    names.len() - 1
                });
                Spline::Points {
                    coordinate,
                    locations: points.iter().map(|point| point.location).collect(),
                    derivatives: points.iter().map(|point| point.derivative).collect(),
                    values: points
                        .iter()
                        .map(|point| self.spline(&point.value, names))
                        .collect::<Result<_, _>>()?,
                }
            }
        })
    }
}

/// Creates the noise of a world with the name from the data.
pub fn create_noise(
    noises: &BTreeMap<String, NoiseParameters>,
    random: PositionalRandom,
    name: &str,
) -> Result<Noise, WorldgenError> {
    let parameters = noises
        .get(name)
        .ok_or_else(|| WorldgenError::Missing(format!("noise {name}")))?;
    let mut random = random.for_name(&format!("minecraft:{name}"));
    Ok(parameters.create(&mut random))
}

impl Spline {
    /// `coordinate` returns the value of a coordinate.
    fn get(&self, coordinate: &mut impl FnMut(usize) -> f32) -> f32 {
        let (input, locations, derivatives, values) = match self {
            Self::Constant(value) => return *value,
            Self::Points {
                coordinate: index,
                locations,
                derivatives,
                values,
            } => (coordinate(*index), locations, derivatives, values),
        };
        let next = locations.partition_point(|location| input >= *location);
        if next == 0 || next == locations.len() {
            // Outside of the curve it goes on straight.
            let last = next.saturating_sub(1);
            let value = values[last].get(coordinate);
            let derivative = derivatives[last];
            return if derivative == 0.0 {
                value
            } else {
                value + derivative * (input - locations[last])
            };
        }
        let last = next - 1;
        let width = locations[next] - locations[last];
        let share = (input - locations[last]) / width;
        let from = values[last].get(coordinate);
        let to = values[next].get(coordinate);
        let start = derivatives[last] * width - (to - from);
        let end = -derivatives[next] * width + (to - from);
        mix(share, from, to) + share * (1.0 - share) * mix(share, start, end)
    }
}

/// Calculates functions and remembers results. Every chunk needs a new one.
#[derive(Debug)]
pub struct Sampler<'a> {
    functions: &'a Functions,
    cells: Vec<Cell>,
    /// Memory that can be used again
    spare: Vec<Vec<f32>>,
}

/// What is known about a function whose results are remembered
#[derive(Debug, Default)]
struct Cell {
    volume: Option<(Volume, Vec<f32>)>,
    point: Option<([i32; 3], f32)>,
}

impl<'a> Sampler<'a> {
    pub fn new(functions: &'a Functions) -> Self {
        Self {
            functions,
            cells: (0..functions.cache_count)
                .map(|_| Cell::default())
                .collect(),
            spare: Vec::new(),
        }
    }

    /// The values for all points of a volume in the order of [`Volume`]
    pub fn volume(&mut self, function: FunctionId, volume: &Volume) -> Vec<f32> {
        let mut values = self.buffer(volume);
        self.fill(function, volume, &mut values);
        values
    }

    /// Gives back memory from [`Self::volume`].
    pub fn recycle(&mut self, values: Vec<f32>) {
        self.spare.push(values);
    }

    fn buffer(&mut self, volume: &Volume) -> Vec<f32> {
        let mut values = self.spare.pop().unwrap_or_default();
        values.clear();
        values.resize(volume.len(), 0.0);
        values
    }

    pub fn value(&mut self, function: FunctionId, [x, y, z]: [i32; 3]) -> f32 {
        let functions = self.functions;
        let place = [x, y, z];
        match &functions.nodes[function.0] {
            Node::Constant(value) => *value,
            Node::Unary(operation, input) => operation.apply(self.value(*input, place)),
            Node::Binary(operation, left, right) => {
                let left = self.value(*left, place);
                if left == 0.0 && matches!(operation, Binary::Mul | Binary::Div) {
                    return 0.0;
                }
                operation.apply(left, self.value(*right, place))
            }
            Node::Clamp { input, min, max } => self.value(*input, place).clamp(*min, *max),
            Node::Lerp {
                alpha,
                first,
                second,
            } => {
                let alpha = self.value(*alpha, place);
                if alpha == 0.0 {
                    self.value(*first, place)
                } else if alpha == 1.0 {
                    self.value(*second, place)
                } else {
                    let first = self.value(*first, place);
                    mix(alpha, first, self.value(*second, place))
                }
            }
            Node::RangeChoice {
                input,
                min,
                max,
                inside,
                outside,
            } => {
                let is_inside = (*min..*max).contains(&self.value(*input, place));
                self.value(if is_inside { *inside } else { *outside }, place)
            }
            Node::IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                let index = interval(thresholds, self.value(*input, place));
                self.value(functions[index], place)
            }
            Node::Gradient {
                axis,
                from,
                ends,
                value,
                factor,
            } => {
                let coordinate = match axis {
                    Axis::X => x,
                    Axis::Y => y,
                    Axis::Z => z,
                };
                gradient(coordinate, *from, *ends, *value, *factor)
            }
            Node::Noise {
                noise,
                xz_scale,
                y_scale,
            } => noise.get(
                f64::from(x) * xz_scale,
                f64::from(y) * y_scale,
                f64::from(z) * xz_scale,
            ),
            Node::ShiftedNoise {
                noise,
                xz_scale,
                y_scale,
                shift_x,
                shift_z,
            } => {
                let shift_x = f64::from(self.value(*shift_x, place));
                let shift_z = f64::from(self.value(*shift_z, place));
                noise.get(
                    f64::from(x) * xz_scale + shift_x,
                    f64::from(y) * y_scale,
                    f64::from(z) * xz_scale + shift_z,
                )
            }
            Node::TransposedNoise(noise) => {
                let [x, z] = [x, z].map(|value| f64::from(value) * SHIFT_SCALE);
                noise.get(z, x, 0.0) * (1.0 / SHIFT_SCALE as f32)
            }
            Node::Spline {
                spline,
                coordinates,
            } => {
                let mut known = vec![None; coordinates.len()];
                spline.get(&mut |index| {
                    *known[index].get_or_insert_with(|| self.value(coordinates[index], place))
                })
            }
            Node::Interpolated {
                input,
                size_xz,
                size_y,
            } => {
                let step = [*size_xz, *size_y, *size_xz];
                let inside = [0, 1, 2].map(|axis| place[axis].rem_euclid(step[axis]));
                if inside == [0, 0, 0] {
                    return self.value(*input, place);
                }
                let volume = Volume {
                    size: [2, 2, 2],
                    min: [0, 1, 2].map(|axis| place[axis] - inside[axis]),
                    step,
                };
                let corners = self.volume(*input, &volume);
                let [x, y, z] = [0, 1, 2].map(|axis| inside[axis] as f32 / step[axis] as f32);
                // Columns come first, then x and at last z.
                let along_x =
                    |y: usize, z: usize| mix(x, corners[y + 4 * z], corners[y + 2 + 4 * z]);
                let along_y = |z: usize| mix(y, along_x(0, z), along_x(1, z));
                let value = mix(z, along_y(0), along_y(1));
                self.recycle(corners);
                value
            }
            Node::FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => {
                let upper_bound = self.value(*upper_bound, place);
                self.top_surface(*density, [x, z], upper_bound, *lower_bound, *cell_height)
            }
            Node::Cache { cell, input } => {
                let known = &self.cells[*cell];
                if let Some((other, value)) = known.point
                    && other == place
                {
                    return value;
                }
                if let Some((volume, values)) = &known.volume
                    && let Some(index) = volume.index_of(place)
                {
                    return values[index];
                }
                let value = self.value(*input, place);
                self.cells[*cell].point = Some((place, value));
                value
            }
            Node::Slice { axes, input } => {
                let mut place = place;
                for (axis, coordinate) in place.iter_mut().enumerate() {
                    if axes & (1 << axis) != 0 {
                        *coordinate = 0;
                    }
                }
                self.value(*input, place)
            }
        }
    }

    fn top_surface(
        &mut self,
        density: FunctionId,
        [x, z]: [i32; 2],
        upper_bound: f32,
        lower_bound: i32,
        cell_height: i32,
    ) -> f32 {
        let mut y = (upper_bound / cell_height as f32).floor() as i32 * cell_height;
        while y > lower_bound {
            if self.value(density, [x, y, z]) > 0.0 {
                return y as f32;
            }
            y -= cell_height;
        }
        lower_bound as f32
    }

    fn fill(&mut self, function: FunctionId, volume: &Volume, values: &mut [f32]) {
        let functions = self.functions;
        match &functions.nodes[function.0] {
            Node::Constant(value) => values.fill(*value),
            Node::Unary(operation, input) => {
                self.fill(*input, volume, values);
                let operation = *operation;
                values
                    .iter_mut()
                    .for_each(|value| *value = operation.apply(*value));
            }
            Node::Binary(operation, left, right) => {
                self.fill(*left, volume, values);
                let right = self.volume(*right, volume);
                for (value, right) in values.iter_mut().zip(&right) {
                    *value = operation.apply(*value, *right);
                }
                self.recycle(right);
            }
            Node::Clamp { input, min, max } => {
                self.fill(*input, volume, values);
                values
                    .iter_mut()
                    .for_each(|value| *value = value.clamp(*min, *max));
            }
            Node::Lerp {
                alpha,
                first,
                second,
            } => {
                self.fill(*alpha, volume, values);
                let first = self.volume(*first, volume);
                let second = self.volume(*second, volume);
                for (value, (first, second)) in values.iter_mut().zip(first.iter().zip(&second)) {
                    *value = lerp(*value, *first, *second);
                }
                self.recycle(first);
                self.recycle(second);
            }
            Node::RangeChoice {
                input,
                min,
                max,
                inside,
                outside,
            } => {
                self.fill(*inside, volume, values);
                let input = self.volume(*input, volume);
                let outside = self.volume(*outside, volume);
                for (value, (input, outside)) in values.iter_mut().zip(input.iter().zip(&outside)) {
                    if !(*min..*max).contains(input) {
                        *value = *outside;
                    }
                }
                self.recycle(input);
                self.recycle(outside);
            }
            Node::IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                self.fill(*input, volume, values);
                // Calculates only the function that a place needs.
                let columns = values.chunks_exact_mut(volume.size[1]);
                for (column, [x, z]) in columns.zip(volume.columns()) {
                    let mut y = volume.min[1];
                    let selected = |value: &f32| interval(thresholds, *value);
                    for values in column.chunk_by_mut(|a, b| selected(a) == selected(b)) {
                        let part = Volume {
                            size: [1, values.len(), 1],
                            min: [x, y, z],
                            step: volume.step,
                        };
                        y += values.len() as i32 * volume.step[1];
                        self.fill(functions[selected(&values[0])], &part, values);
                    }
                }
            }
            Node::Gradient {
                axis,
                from,
                ends,
                value,
                factor,
            } => {
                let compute = |coordinate| gradient(coordinate, *from, *ends, *value, *factor);
                let height = volume.size[1];
                match axis {
                    Axis::Y => {
                        let (first, rest) = values.split_at_mut(height);
                        for (value, y) in first.iter_mut().zip(volume.axis(1)) {
                            *value = compute(y);
                        }
                        for column in rest.chunks_exact_mut(height) {
                            column.copy_from_slice(first);
                        }
                    }
                    Axis::X | Axis::Z => {
                        for (column, [x, z]) in
                            values.chunks_exact_mut(height).zip(volume.columns())
                        {
                            column.fill(compute(if *axis == Axis::X { x } else { z }));
                        }
                    }
                }
            }
            Node::Noise {
                noise,
                xz_scale,
                y_scale,
            } => {
                values.fill(0.0);
                noise.add_to(values, volume, *xz_scale, *y_scale, 1.0);
            }
            Node::ShiftedNoise {
                noise,
                xz_scale,
                y_scale,
                shift_x,
                shift_z,
            } => {
                self.fill(*shift_x, volume, values);
                let shift_z = self.volume(*shift_z, volume);
                let height = volume.size[1];
                let columns = values
                    .chunks_exact_mut(height)
                    .zip(shift_z.chunks_exact(height));
                for ((values, shifts), [x, z]) in columns.zip(volume.columns()) {
                    let (x, z) = (f64::from(x) * xz_scale, f64::from(z) * xz_scale);
                    for ((value, shift_z), y) in values.iter_mut().zip(shifts).zip(volume.axis(1)) {
                        let (x, z) = (x + f64::from(*value), z + f64::from(*shift_z));
                        *value = noise.get(x, f64::from(y) * y_scale, z);
                    }
                }
                self.recycle(shift_z);
            }
            Node::TransposedNoise(noise) => {
                let [size, min, step] =
                    [volume.size.map(|size| size as i32), volume.min, volume.step];
                let transposed = Volume {
                    size: [size[2] as usize, size[0] as usize, 1],
                    min: [min[2], min[0], 0],
                    step: [step[2], step[0], 1],
                };
                let mut buffer = self.buffer(&transposed);
                let amplitude = 1.0 / SHIFT_SCALE as f32;
                noise.add_to(
                    &mut buffer,
                    &transposed,
                    SHIFT_SCALE,
                    SHIFT_SCALE,
                    amplitude,
                );
                let columns = values.chunks_exact_mut(volume.size[1]);
                // Both have x as the axis that changes first.
                for (column, value) in columns.zip(&buffer) {
                    column.fill(*value);
                }
                self.recycle(buffer);
            }
            Node::Spline {
                spline,
                coordinates,
            } => {
                let mut known = vec![None; coordinates.len()];
                for (index, value) in values.iter_mut().enumerate() {
                    *value = spline.get(&mut |coordinate| {
                        let values: &mut Vec<f32> = known[coordinate]
                            .get_or_insert_with(|| self.volume(coordinates[coordinate], volume));
                        values[index]
                    });
                }
                self.spare.extend(known.into_iter().flatten());
            }
            Node::Interpolated {
                input,
                size_xz,
                size_y,
            } => self.interpolate(*input, [*size_xz, *size_y, *size_xz], volume, values),
            Node::FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => {
                self.fill(*upper_bound, volume, values);
                for (value, place) in values.iter_mut().zip(volume.columns()) {
                    *value = self.top_surface(*density, place, *value, *lower_bound, *cell_height);
                }
            }
            Node::Cache { cell, input } => {
                let known = self.cells[*cell].volume.take();
                let known = match known {
                    Some((other, known)) if other == *volume => known,
                    other => {
                        self.spare.extend(other.map(|(_, buffer)| buffer));
                        self.volume(*input, volume)
                    }
                };
                values.copy_from_slice(&known);
                self.cells[*cell].volume = Some((*volume, known));
            }
            Node::Slice { axes, input } => {
                let mut slice = *volume;
                for axis in 0..3 {
                    if axes & (1 << axis) != 0 {
                        slice.size[axis] = 1;
                        slice.min[axis] = 0;
                    }
                }
                if slice == *volume {
                    return self.fill(*input, volume, values);
                }
                let known = self.volume(*input, &slice);
                let mut values = values.iter_mut();
                for z in 0..volume.size[2] {
                    let z = if slice.size[2] == 1 { 0 } else { z };
                    for x in 0..volume.size[0] {
                        let x = if slice.size[0] == 1 { 0 } else { x };
                        let start = (x + z * slice.size[0]) * slice.size[1];
                        let column = &known[start..start + slice.size[1]];
                        for (y, value) in (0..volume.size[1]).zip(&mut values) {
                            *value = column[if slice.size[1] == 1 { 0 } else { y }];
                        }
                    }
                }
                self.recycle(known);
            }
        }
    }

    /// Calculates the input only for the corners of cells of a certain size.
    fn interpolate(
        &mut self,
        input: FunctionId,
        cell: [i32; 3],
        volume: &Volume,
        values: &mut [f32],
    ) {
        let axes = [0, 1, 2];
        let is_on_corners = axes.iter().all(|&axis| {
            (volume.step[axis] == cell[axis] || volume.size[axis] == 1)
                && volume.min[axis].rem_euclid(cell[axis]) == 0
        });
        if is_on_corners {
            return self.fill(input, volume, values);
        }
        if volume.step != [1, 1, 1] {
            let blocks = Volume {
                size: axes.map(|axis| volume.size[axis] * volume.step[axis] as usize),
                min: volume.min,
                step: [1, 1, 1],
            };
            let mut buffer = self.buffer(&blocks);
            self.interpolate(input, cell, &blocks, &mut buffer);
            let mut values = values.iter_mut();
            for z in 0..volume.size[2] {
                for x in 0..volume.size[0] {
                    for (y, value) in (0..volume.size[1]).zip(&mut values) {
                        let index = [x, y, z];
                        let [x, y, z] = axes.map(|axis| index[axis] * volume.step[axis] as usize);
                        *value = buffer[blocks.index([x, y, z])];
                    }
                }
            }
            return self.recycle(buffer);
        }

        let last = axes.map(|axis| volume.min[axis] + volume.size[axis] as i32 - 1);
        let first_cell = axes.map(|axis| volume.min[axis].div_euclid(cell[axis]));
        let cells = axes.map(|axis| {
            let count = last[axis].div_euclid(cell[axis]) - first_cell[axis] + 1;
            count as usize
        });
        let corners = Volume {
            size: axes.map(|axis| {
                let ends_on_corner = last[axis].rem_euclid(cell[axis]) == 0;
                cells[axis] + usize::from(!ends_on_corner)
            }),
            min: axes.map(|axis| first_cell[axis] * cell[axis]),
            step: cell,
        };
        let known = self.volume(input, &corners);
        let inverse = cell.map(|size| 1.0 / size as f32);
        for cell_z in 0..cells[2] {
            let next_z = (cell_z + 1).min(corners.size[2] - 1);
            for cell_x in 0..cells[0] {
                let next_x = (cell_x + 1).min(corners.size[0] - 1);
                for cell_y in 0..cells[1] {
                    let next_y = (cell_y + 1).min(corners.size[1] - 1);
                    let corner = |x, y, z| known[corners.index([x, y, z])];
                    let edges = [
                        (
                            corner(cell_x, cell_y, cell_z),
                            corner(cell_x, cell_y, next_z),
                        ),
                        (
                            corner(cell_x, next_y, cell_z),
                            corner(cell_x, next_y, next_z),
                        ),
                        (
                            corner(next_x, cell_y, cell_z),
                            corner(next_x, cell_y, next_z),
                        ),
                        (
                            corner(next_x, next_y, cell_z),
                            corner(next_x, next_y, next_z),
                        ),
                    ];
                    let index = [cell_x, cell_y, cell_z];
                    // Where the cell begins in the volume, and which part of it
                    // lies inside
                    let start = axes.map(|axis| {
                        corners.min[axis] + index[axis] as i32 * cell[axis] - volume.min[axis]
                    });
                    let from = start.map(|start| (-start).max(0));
                    let to =
                        axes.map(|axis| cell[axis].min(volume.size[axis] as i32 - start[axis]));
                    for z in from[2]..to[2] {
                        let share = z as f32 * inverse[2];
                        let [a, b, c, d] = edges.map(|(from, to)| mix(share, from, to));
                        for x in from[0]..to[0] {
                            let share = x as f32 * inverse[0];
                            let bottom = mix(share, a, c);
                            let top = mix(share, b, d);
                            let step = (top - bottom) * inverse[1];
                            let mut value = bottom + step * from[1] as f32;
                            let place = [start[0] + x, start[1] + from[1], start[2] + z];
                            let place = volume.index(place.map(|value| value as usize));
                            let height = (to[1] - from[1]) as usize;
                            for result in &mut values[place..place + height] {
                                *result = value;
                                value += step;
                            }
                        }
                    }
                }
            }
        }
        self.recycle(known);
    }
}

fn gradient(coordinate: i32, from: i32, (min, max): (i32, i32), value: f32, factor: f32) -> f32 {
    value + (coordinate.clamp(min, max) - from) as f32 * factor
}

/// The position of the first threshold above a value
fn interval(thresholds: &[f32], value: f32) -> usize {
    let above = thresholds.iter().position(|threshold| value < *threshold);
    above.unwrap_or(thresholds.len())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::super::parameters::Parameters;
    use super::super::random::WorldRandom;
    use super::*;

    const POINTS: [[i32; 3]; 7] = [
        [0, 0, 0],
        [5, 70, -3],
        [-1000, -50, 2003],
        [123_456, 120, -654_321],
        [-29_999_000, -12, 29_999_001],
        [777, 250, -1313],
        [40, -63, 88],
    ];
    /// A chunk, the corners of its cells, and two odd ones
    const VOLUMES: [Volume; 4] = [
        volume([16, 384, 16], [0, -64, 0], [1, 1, 1]),
        volume([5, 49, 5], [-160, -64, 1600], [4, 8, 4]),
        volume([3, 7, 2], [1001, -13, -997], [1, 1, 1]),
        volume([4, 3, 5], [-8, -60, 12], [2, 8, 4]),
    ];

    const fn volume(size: [usize; 3], min: [i32; 3], step: [i32; 3]) -> Volume {
        Volume { size, min, step }
    }

    fn hash(values: &[f32]) -> u64 {
        values.iter().fold(0xcbf2_9ce4_8422_2325, |hash, value| {
            (hash ^ u64::from(value.to_bits())).wrapping_mul(0x100_0000_01b3)
        })
    }

    #[test]
    fn functions_are_those_of_vanilla() {
        let parameters = Parameters::get().expect("the parameters");
        let mut count = 0;
        for line in include_str!("data/density.txt").lines() {
            if line.starts_with('#') {
                continue;
            }
            let mut words = line.split(' ');
            let mut word = || words.next().expect("a word");
            let (kind, seed, name) = (word(), word(), word());
            let random = WorldRandom::modern(seed.parse().expect("a seed")).fork_positional();
            let (functions, noises) = (&parameters.density_function, &parameters.noise);
            let mut compiler = Compiler::new(functions, noises, random);
            let function = compiler.compile(&Function::Named(name.into()));
            let function = function.unwrap_or_else(|error| panic!("{name}: {error}"));
            let functions = compiler.finish();
            let values: Vec<_> = if kind == "points" {
                let value = |point| Sampler::new(&functions).value(function, point);
                let values = POINTS.map(|point| format!("{:x}", value(point).to_bits()));
                values.into()
            } else {
                let values = |volume: &_| Sampler::new(&functions).volume(function, volume);
                let values = VOLUMES.map(|volume| format!("{:x}", hash(&values(&volume))));
                values.into()
            };
            assert_eq!(values, words.collect::<Vec<_>>(), "{kind} of {name}");
            count += 1;
        }
        assert_eq!(count, 112);
    }
}
