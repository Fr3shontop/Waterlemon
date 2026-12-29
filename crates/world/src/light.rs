//! How light spreads.
//!
//! Every step costs one level, more in blocks such as water and leaves. Only the
//! full light of the sky gets down through transparent blocks without a loss.

use std::collections::VecDeque;

use waterlemon_data::StateFacts;

use crate::chunk::Chunk;

/// The brightest level.
pub const MAX_LIGHT: u8 = 15;

/// Levels from 0 to 15 for every block of a section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Light {
    Uniform(u8),
    /// Two levels per byte, the first one in the lower half.
    Each(Box<[u8; 2048]>),
}

impl Light {
    /// `index` must be less than 4096.
    pub fn get(&self, index: usize) -> u8 {
        match self {
            Self::Uniform(level) => *level,
            Self::Each(levels) => levels[index / 2] >> (index % 2 * 4) & 0xF,
        }
    }

    /// `index` must be less than 4096.
    pub(crate) fn set(&mut self, index: usize, level: u8) {
        if let Self::Uniform(old) = *self {
            if old == level {
                return;
            }
            *self = Self::Each(Box::new([old << 4 | old; 2048]));
        }
        if let Self::Each(levels) = self {
            let shift = index % 2 * 4;
            let pair = &mut levels[index / 2];
            *pair = *pair & !(0xF << shift) | level << shift;
        }
    }

    /// The same levels in the smallest storage.
    pub fn compacted(self) -> Self {
        match self {
            Self::Each(levels)
                if levels[0] & 0xF == levels[0] >> 4
                    && levels.iter().all(|pair| *pair == levels[0]) =>
            {
                Self::Uniform(levels[0] & 0xF)
            }
            light => light,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightKind {
    Sky,
    Block,
}

/// The six directions in the order of the bits in `StateFacts::dark_faces`:
/// down, up, north, south, west and east. The opposite one differs only in the
/// lowest bit.
const DIRECTIONS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];
pub const DOWN: usize = 0;

/// Whether the faces between two blocks stop light that goes in this direction.
/// Each may cover only a part of the opening.
pub fn is_closed(from: &StateFacts, to: &StateFacts, direction: usize) -> bool {
    let opposite = direction ^ 1;
    if (from.dark_faces >> direction | to.dark_faces >> opposite) & 1 != 0 {
        return true;
    }
    let (Some(from), Some(to)) = (from.partial_faces, to.partial_faces) else {
        return false;
    };
    let mut rows = from[direction].iter().zip(&to[opposite]);
    rows.all(|(from, to)| from | to == u16::MAX)
}

/// A position relative to the chunk in the middle of an [`Area`].
type Pos = (i32, i32, i32);

/// The chunks that a change can reach: light goes at most 15 blocks, so the
/// chunk in the middle and its neighbours are enough.
pub trait Area {
    /// The chunk that contains the position, or `None` if it is not loaded or
    /// too far away. X and Z are blocks relative to the chunk in the middle.
    fn chunk(&self, x: i32, z: i32) -> Option<&Chunk>;
    fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut Chunk>;
}

/// A single chunk without neighbours.
impl Area for Chunk {
    fn chunk(&self, x: i32, z: i32) -> Option<&Chunk> {
        (x >> 4 == 0 && z >> 4 == 0).then_some(self)
    }

    fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut Chunk> {
        (x >> 4 == 0 && z >> 4 == 0).then_some(self)
    }
}

/// Spreads one kind of light in an area.
pub struct Spread<'a, A> {
    area: &'a mut A,
    kind: LightKind,
    /// Lit blocks whose neighbours may have to get brighter.
    bright: VecDeque<Pos>,
}

impl<'a, A: Area> Spread<'a, A> {
    pub fn new(area: &'a mut A, kind: LightKind) -> Self {
        Self {
            area,
            kind,
            bright: VecDeque::new(),
        }
    }

    fn level(&self, (x, y, z): Pos) -> Option<u8> {
        self.area.chunk(x, z)?.light(self.kind, x & 15, y, z & 15)
    }

    fn set_level(&mut self, (x, y, z): Pos, level: u8) {
        if let Some(chunk) = self.area.chunk_mut(x, z) {
            chunk.set_light(self.kind, x & 15, y, z & 15, level);
        }
    }

    /// The level that light of `level` still has after the step from `from` in
    /// this direction. `None` if there is no block.
    fn after_step(&self, from: Pos, direction: usize, level: u8) -> Option<u8> {
        let to = step(from, direction);
        let facts = |(x, y, z): Pos| {
            let chunk = self.area.chunk(x, z)?;
            Some(chunk.block(x & 15, y, z & 15)?.facts())
        };
        let (old, new) = (facts(from)?, facts(to)?);
        if is_closed(old, new, direction) {
            return Some(0);
        }
        let is_sunshine = self.kind == LightKind::Sky && direction == DOWN && level == MAX_LIGHT;
        let loss = new.light_dampening.max(u8::from(!is_sunshine));
        Some(level.saturating_sub(loss))
    }

    /// Makes a block at least this bright.
    pub fn brighten(&mut self, pos: Pos, level: u8) {
        if self.level(pos).is_some_and(|old| old < level) {
            self.set_level(pos, level);
            self.bright.push_back(pos);
        }
    }

    /// Lets the light of this block reach its neighbours.
    pub fn spread_from(&mut self, pos: Pos) {
        self.bright.push_back(pos);
    }

    /// Removes the light of a block and everything that came from it. What is
    /// left spreads again.
    pub fn darken(&mut self, pos: Pos) {
        let Some(level) = self.level(pos) else {
            return;
        };
        self.set_level(pos, 0);
        let mut dark = VecDeque::from([(pos, level)]);
        while let Some((pos, level)) = dark.pop_front() {
            for direction in 0..DIRECTIONS.len() {
                let next = step(pos, direction);
                let Some(next_level) = self.level(next).filter(|level| *level > 0) else {
                    continue;
                };
                let came_from_here = next_level < level
                    || self.kind == LightKind::Sky
                        && direction == DOWN
                        && level == MAX_LIGHT
                        && next_level == MAX_LIGHT;
                if came_from_here {
                    self.set_level(next, 0);
                    dark.push_back((next, next_level));
                    self.relight_source(next);
                } else {
                    self.bright.push_back(next);
                }
            }
        }
    }

    /// Blocks that emit light keep it.
    fn relight_source(&mut self, pos: Pos) {
        let (x, y, z) = pos;
        if self.kind == LightKind::Block
            && let Some(chunk) = self.area.chunk(x, z)
            && let Some(state) = chunk.block(x & 15, y, z & 15)
        {
            self.brighten(pos, state.facts().light_emission);
        }
    }

    /// Spreads the light until nothing changes any more.
    pub fn run(mut self) {
        while let Some(pos) = self.bright.pop_front() {
            let Some(level) = self.level(pos) else {
                continue;
            };
            for direction in 0..DIRECTIONS.len() {
                if let Some(level) = self.after_step(pos, direction, level) {
                    self.brighten(step(pos, direction), level);
                }
            }
        }
    }
}

fn step((x, y, z): Pos, direction: usize) -> Pos {
    let (dx, dy, dz) = DIRECTIONS[direction];
    (x + dx, y + dy, z + dz)
}

/// Calculates the light of a new chunk without its neighbours.
pub fn light_chunk(chunk: &mut Chunk) {
    let sunny = chunk.fill_sunshine();
    let at = |x: i32, z: i32| sunny.get((z * 16 + x) as usize).copied();
    let mut sky = Spread::new(chunk, LightKind::Sky);
    for (z, x) in (0..16).flat_map(|z| (0..16).map(move |x| (z, x))) {
        let Some(bottom) = at(x, z) else { continue };
        // Only blocks next to darker ones have to spread their light.
        let highest = [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]
            .into_iter()
            .filter(|(x, z)| (0..16).contains(x) && (0..16).contains(z))
            .filter_map(|(x, z)| at(x, z))
            .max();
        for y in bottom..=highest.unwrap_or(bottom).max(bottom) {
            sky.spread_from((x, y, z));
        }
    }
    sky.run();

    let sources = chunk.light_sources();
    let mut lamps = Spread::new(chunk, LightKind::Block);
    for (pos, level) in sources {
        lamps.brighten(pos, level);
    }
    lamps.run();
    chunk.compact_light();
}
