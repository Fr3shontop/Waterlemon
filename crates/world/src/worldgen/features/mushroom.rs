//! Huge mushrooms.

use serde::Deserialize;

use super::Site;
use super::area::{Pos, add, below};
use super::blocks::TAGS;
use super::predicate::Predicate;
use super::provider::StateProvider;
use crate::BlockState;

/// The cap of a red mushroom covers so many layers below the top one.
const RED_CAP_LAYERS: i32 = 3;
/// A stem has no cap around it up to this height.
const BROWN_STEM: i32 = 3;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HugeMushroom {
    cap_provider: StateProvider,
    stem_provider: StateProvider,
    #[serde(default = "HugeMushroom::usual_radius")]
    foliage_radius: i32,
    can_place_on: Predicate,
}

impl HugeMushroom {
    fn usual_radius() -> i32 {
        2
    }

    pub fn place_brown(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let reach = |dy| {
            if dy <= BROWN_STEM {
                0
            } else {
                self.foliage_radius
            }
        };
        let Some(height) = self.find_height(site, pos, reach) else {
            return false;
        };
        let radius = self.foliage_radius;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let is_edge_x = dx.abs() == radius;
                let is_edge_z = dz.abs() == radius;
                if is_edge_x && is_edge_z {
                    continue;
                }
                let sides = [
                    ("west", dx == -radius || (is_edge_z && dx == 1 - radius)),
                    ("east", dx == radius || (is_edge_z && dx == radius - 1)),
                    ("north", dz == -radius || (is_edge_x && dz == 1 - radius)),
                    ("south", dz == radius || (is_edge_x && dz == radius - 1)),
                ];
                self.place_cap(site, pos, [dx, height, dz], &sides);
            }
        }
        self.place_stem(site, pos, height);
        true
    }

    pub fn place_red(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        // The game does not look for room for this cap.
        let Some(height) = self.find_height(site, pos, |_| 0) else {
            return false;
        };
        let inner = self.foliage_radius - 2;
        for dy in height - RED_CAP_LAYERS..=height {
            let radius = self.foliage_radius - i32::from(dy == height);
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let is_edge_x = dx.abs() == radius;
                    let is_edge_z = dz.abs() == radius;
                    if dy < height && is_edge_x == is_edge_z {
                        continue;
                    }
                    let sides = [
                        ("up", dy >= height - 1),
                        ("west", dx < -inner),
                        ("east", dx > inner),
                        ("north", dz < -inner),
                        ("south", dz > inner),
                    ];
                    self.place_cap(site, pos, [dx, dy, dz], &sides);
                }
            }
        }
        self.place_stem(site, pos, height);
        true
    }

    /// A random height if there is room for it. `reach` tells for every layer
    /// how far to look for room.
    fn find_height(
        &self,
        site: &mut Site<'_>,
        pos: Pos,
        reach: impl Fn(i32) -> i32,
    ) -> Option<i32> {
        let mut height = site.random.below(3) + 4;
        if site.random.below(12) == 0 {
            height *= 2;
        }
        let area = &site.area;
        let is_in_world = area.is_in_height(pos[1] - 1) && area.is_in_height(pos[1] + height + 1);
        if !is_in_world || !self.can_place_on.test(area, below(pos)) {
            return None;
        }
        let is_free = (0..=height).all(|dy| {
            let radius = reach(dy);
            (-radius..=radius).all(|dx| {
                (-radius..=radius).all(|dz| {
                    let state = area.get(add(pos, [dx, dy, dz]));
                    state.facts().is_air || TAGS.leaves.contains(state)
                })
            })
        });
        is_free.then_some(height)
    }

    fn place_cap(&self, site: &mut Site<'_>, pos: Pos, offset: Pos, sides: &[(&str, bool)]) {
        let mut state = self.cap_provider.state(site, pos);
        for (side, is_outside) in sides {
            let value = if *is_outside { "true" } else { "false" };
            state = state.with(side, value).unwrap_or(state);
        }
        Self::replace(site, add(pos, offset), state);
    }

    fn place_stem(&self, site: &mut Site<'_>, pos: Pos, height: i32) {
        for dy in 0..height {
            let state = self.stem_provider.state(site, pos);
            Self::replace(site, add(pos, [0, dy, 0]), state);
        }
    }

    fn replace(site: &mut Site<'_>, pos: Pos, state: BlockState) {
        let old = site.area.get(pos);
        if old.facts().is_air || TAGS.replaceable_by_mushrooms.contains(old) {
            site.area.set(pos, state);
        }
    }
}
