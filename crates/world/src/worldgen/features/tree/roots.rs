//! Mangrove roots, which lift a tree above the ground.

use serde::Deserialize;
use waterlemon_common::Direction;

use super::{Growth, can_grow};
use crate::BlockState;
use crate::worldgen::features::area::{Area, Pos, above, below, step};
use crate::worldgen::features::blocks::BlockSet;
use crate::worldgen::features::plants::{HORIZONTAL, with_water};
use crate::worldgen::features::provider::StateProvider;
use crate::worldgen::random::WorldRandom;
use crate::worldgen::values::IntValue;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roots {
    #[serde(rename = "type")]
    _kind: Kind,
    trunk_offset_y: IntValue,
    root_provider: StateProvider,
    above_root_placement: AboveRoots,
    mangrove_root_placement: Placement,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    MangroveRootPlacer,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AboveRoots {
    above_root_provider: StateProvider,
    above_root_placement_chance: f32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    can_grow_through: BlockSet,
    muddy_roots_in: BlockSet,
    muddy_roots_provider: StateProvider,
    max_root_width: i32,
    max_root_length: usize,
    random_skew_chance: f32,
}

/// One of the four roots of a tree
struct Search<'a, 'b> {
    area: &'a Area<'b>,
    random: &'a mut WorldRandom,
    side: Direction,
    trunk: Pos,
    places: Vec<Pos>,
}

impl Roots {
    pub fn height(&self, random: &mut WorldRandom) -> i32 {
        self.trunk_offset_y.sample(random)
    }

    fn can_replace(&self, state: BlockState) -> bool {
        let placement = &self.mangrove_root_placement;
        can_grow(state) || placement.can_grow_through.contains(state)
    }

    /// Lets the roots grow from a trunk above the ground. Returns whether all of
    /// them have enough room.
    pub fn place(&self, tree: &mut Growth<'_, '_>, ground: Pos, trunk: Pos) -> bool {
        let area = &tree.site.area;
        let mut column = (ground[1]..trunk[1]).map(|y| [ground[0], y, ground[2]]);
        if !column.all(|pos| self.can_replace(area.get(pos))) {
            return false;
        }
        let mut places = vec![below(trunk)];
        for side in HORIZONTAL {
            let start = step(trunk, side, 1);
            let mut search = Search {
                area,
                random: &mut tree.site.random,
                side,
                trunk,
                places: Vec::new(),
            };
            if !self.find(&mut search, start, 0) {
                return false;
            }
            places.append(&mut search.places);
            places.push(start);
        }
        for pos in places {
            self.place_root(tree, pos);
        }
        true
    }

    /// Follows a root down to the ground. Returns whether it is short enough.
    fn find(&self, search: &mut Search<'_, '_>, pos: Pos, length: usize) -> bool {
        let max = self.mangrove_root_placement.max_root_length;
        if length == max || search.places.len() > max {
            return false;
        }
        for pos in self.next(search, pos).into_iter().flatten() {
            if self.can_replace(search.area.get(pos)) {
                search.places.push(pos);
                if !self.find(search, pos, length + 1) {
                    return false;
                }
            }
        }
        true
    }

    /// Where a root goes next
    fn next(&self, search: &mut Search<'_, '_>, pos: Pos) -> [Option<Pos>; 2] {
        let placement = &self.mangrove_root_placement;
        let distance = [0, 1, 2].map(|axis| (pos[axis] - search.trunk[axis]).abs());
        let width = distance.iter().sum::<i32>();
        let down = below(pos);
        let outwards = step(pos, search.side, 1);
        if width > placement.max_root_width {
            return [Some(down), None];
        }
        let is_skewed = search.random.float() < placement.random_skew_chance;
        if width > placement.max_root_width - 3 {
            return [Some(down), is_skewed.then(|| below(outwards))];
        }
        let goes_outwards = !is_skewed && search.random.bool();
        [Some(if goes_outwards { outwards } else { down }), None]
    }

    fn place_root(&self, tree: &mut Growth<'_, '_>, pos: Pos) {
        let placement = &self.mangrove_root_placement;
        let old = tree.site.area.get(pos);
        if placement.muddy_roots_in.contains(old) {
            set(tree, pos, &placement.muddy_roots_provider);
            return;
        }
        if !self.can_replace(old) {
            return;
        }
        set(tree, pos, &self.root_provider);
        let moss = &self.above_root_placement;
        let has_moss = tree.site.random.float() < moss.above_root_placement_chance;
        if has_moss && tree.site.area.is_air(above(pos)) {
            set(tree, above(pos), &moss.above_root_provider);
        }
    }
}

fn set(tree: &mut Growth<'_, '_>, pos: Pos, provider: &StateProvider) {
    let state = provider.state(tree.site, pos);
    let state = with_water(&tree.site.area, state, pos);
    tree.roots.insert(pos);
    tree.site.area.set(pos, state);
}
