//! Patches of moss or clay with plants on them.

use serde::Deserialize;
use waterlemon_common::Direction;

use super::area::{Area, Pos, add, step};
use super::blocks::{BlockSet, WATER, is_same};
use super::place_set::PlaceSet;
use super::plants::HORIZONTAL;
use super::provider::StateProvider;
use super::{Link, Placed, Site};
use crate::worldgen::values::IntValue;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VegetationPatch {
    replaceable: BlockSet,
    ground_state: StateProvider,
    vegetation_feature: Link<Placed>,
    surface: Surface,
    depth: IntValue,
    /// How often the ground is one block deeper
    extra_bottom_block_chance: f32,
    vertical_range: i32,
    vegetation_chance: f32,
    xz_radius: IntValue,
    /// How often the ground changes at the border of the patch
    extra_edge_column_chance: f32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Surface {
    Floor,
    Ceiling,
}

impl VegetationPatch {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let ground = self.place_ground(site, pos);
        for pos in ground.iter() {
            if self.has_plant(site) {
                self.vegetation_feature
                    .place(site, step(pos, self.outwards(), 1));
            }
        }
        !ground.is_empty()
    }

    /// Like `place`, but the ground becomes water where it cannot flow away.
    pub fn place_in_water(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let ground = self.place_ground(site, pos);
        let ground = ground.iter().filter(|pos| is_enclosed(&site.area, *pos));
        let ground = ground.collect::<PlaceSet>();
        for pos in ground.iter() {
            site.area.set(pos, WATER);
        }
        for pos in ground.iter() {
            if self.has_plant(site) && self.vegetation_feature.place(site, pos) {
                let plant = site.area.get(pos);
                if let Some(plant) = plant.with("waterlogged", "true") {
                    site.area.set(pos, plant);
                }
            }
        }
        !ground.is_empty()
    }

    fn has_plant(&self, site: &mut Site<'_>) -> bool {
        self.vegetation_chance > 0.0 && site.random.float() < self.vegetation_chance
    }

    fn outwards(&self) -> Direction {
        match self.surface {
            Surface::Floor => Direction::Up,
            Surface::Ceiling => Direction::Down,
        }
    }

    /// Replaces the ground and returns the blocks at its surface.
    fn place_ground(&self, site: &mut Site<'_>, center: Pos) -> PlaceSet {
        let radius = [(); 2].map(|()| self.xz_radius.sample(&mut site.random) + 1);
        let mut ground = PlaceSet::default();
        for dx in -radius[0]..=radius[0] {
            for dz in -radius[1]..=radius[1] {
                let is_edge = [dx.abs() == radius[0], dz.abs() == radius[1]];
                let chance = self.extra_edge_column_chance;
                let is_part = match is_edge {
                    [true, true] => false,
                    [false, false] => true,
                    _ => chance != 0.0 && site.random.float() <= chance,
                };
                if is_part && let Some(pos) = self.place_column(site, add(center, [dx, 0, dz])) {
                    ground.insert(pos);
                }
            }
        }
        ground
    }

    fn place_column(&self, site: &mut Site<'_>, start: Pos) -> Option<Pos> {
        let outwards = self.outwards();
        let inwards = outwards.opposite();
        let mut pos = start;
        for (direction, is_passed) in [(inwards, true), (outwards, false)] {
            for _ in 0..self.vertical_range {
                if site.area.is_air(pos) != is_passed {
                    break;
                }
                pos = step(pos, direction, 1);
            }
        }
        let surface = step(pos, inwards, 1);
        let is_sturdy = site.area.get(surface).has_sturdy_face(outwards);
        if !site.area.is_air(pos) || !is_sturdy {
            return None;
        }
        let extra_chance = self.extra_bottom_block_chance;
        let depth = self.depth.sample(&mut site.random);
        let is_deeper = extra_chance > 0.0 && site.random.float() < extra_chance;
        let mut pos = surface;
        for index in 0..depth + i32::from(is_deeper) {
            let state = self.ground_state.state(site, pos);
            let old = site.area.get(pos);
            if is_same(state, old) {
                continue;
            }
            if !self.replaceable.contains(old) {
                return (index != 0).then_some(surface);
            }
            site.area.set(pos, state);
            pos = step(pos, inwards, 1);
        }
        Some(surface)
    }
}

/// Whether water cannot flow away from the place.
fn is_enclosed(area: &Area<'_>, pos: Pos) -> bool {
    let mut sides = HORIZONTAL.into_iter().chain([Direction::Down]);
    sides.all(|side| {
        area.get(step(pos, side, 1))
            .has_sturdy_face(side.opposite())
    })
}
