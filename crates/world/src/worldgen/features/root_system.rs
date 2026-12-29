//! Trees with roots that reach down into caves.

use serde::Deserialize;
use waterlemon_common::Direction;

use super::area::{HeightKind, Pos, above, add, below};
use super::blocks::BlockSet;
use super::plants::can_stand;
use super::predicate::Predicate;
use super::provider::StateProvider;
use super::{Link, Placed, Site};
use crate::worldgen::random::WorldRandom;

/// The data also has rules about how even the ground must be, but all of them
/// are zero, which means that it does not matter.
#[derive(Debug, Deserialize)]
pub struct RootSystem {
    feature: Link<Placed>,
    required_vertical_space_for_tree: i32,
    allowed_vertical_water_for_tree: i32,
    allowed_tree_position: Predicate,
    root_radius: i32,
    root_replaceable: BlockSet,
    root_state_provider: StateProvider,
    root_placement_attempts: usize,
    root_column_max_height: i32,
    hanging_root_radius: i32,
    hanging_roots_vertical_span: i32,
    hanging_root_state_provider: StateProvider,
    hanging_root_placement_attempts: usize,
}

/// A random number that is around zero most of the time
fn offset(random: &mut WorldRandom, size: i32) -> i32 {
    random.below(size) - random.below(size)
}

impl RootSystem {
    /// `pos` is a place in a cave. The tree grows on the ground above it.
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        if !site.area.is_air(pos) {
            return false;
        }
        if let Some(height) = self.place_tree(site, pos) {
            for dy in 0..height {
                self.place_roots(site, add(pos, [0, dy, 0]));
            }
            self.place_hanging_roots(site, pos);
        }
        true
    }

    /// Returns how long the roots are if there is a place for the tree.
    fn place_tree(&self, site: &mut Site<'_>, [x, y, z]: Pos) -> Option<i32> {
        for height in 0..self.root_column_max_height {
            let pos = [x, y + 1 + height, z];
            if site.area.height(HeightKind::WorldSurface, x, z) < pos[1] {
                return None;
            }
            if !self.allowed_tree_position.test(&site.area, pos) || !self.has_space(site, pos) {
                continue;
            }
            let ground = site.area.get(below(pos)).facts();
            if ground.lava > 0 || !ground.is_solid {
                return None;
            }
            if self.feature.place(site, pos) {
                return Some(height);
            }
        }
        None
    }

    fn has_space(&self, site: &Site<'_>, pos: Pos) -> bool {
        (1..=self.required_vertical_space_for_tree).all(|dy| {
            let state = site.area.get(add(pos, [0, dy, 0])).facts();
            let can_be_wet = dy < self.allowed_vertical_water_for_tree;
            state.is_air || (can_be_wet && state.water > 0)
        })
    }

    fn place_roots(&self, site: &mut Site<'_>, pos: Pos) {
        for _ in 0..self.root_placement_attempts {
            let [x, z] = [(); 2].map(|()| offset(&mut site.random, self.root_radius));
            let pos = add(pos, [x, 0, z]);
            if self.root_replaceable.contains(site.area.get(pos)) {
                let state = self.root_state_provider.state(site, pos);
                site.area.set(pos, state);
            }
        }
    }

    fn place_hanging_roots(&self, site: &mut Site<'_>, pos: Pos) {
        let sizes = [
            self.hanging_root_radius,
            self.hanging_roots_vertical_span,
            self.hanging_root_radius,
        ];
        for _ in 0..self.hanging_root_placement_attempts {
            let pos = add(pos, sizes.map(|size| offset(&mut site.random, size)));
            if !site.area.is_air(pos) {
                continue;
            }
            let state = self.hanging_root_state_provider.state(site, pos);
            let ceiling = site.area.get(above(pos));
            if can_stand(&site.area, state, pos) && ceiling.has_sturdy_face(Direction::Down) {
                site.area.set(pos, state);
            }
        }
    }
}
