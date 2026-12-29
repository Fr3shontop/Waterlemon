//! What happens to a finished tree and to the blocks next to it.

use waterlemon_common::Direction;

use super::MAX_DISTANCE;
use crate::BlockState;
use crate::worldgen::features::area::{Area, Pos, add, step};
use crate::worldgen::features::blocks::TAGS;
use crate::worldgen::features::place_set::PlaceSet;
use crate::worldgen::features::plants::react;

/// The box around a tree with the places that belong to it
struct Shape {
    min: Pos,
    size: [i32; 3],
    is_part: Vec<bool>,
}

impl Shape {
    fn around(mut places: impl Iterator<Item = Pos>) -> Option<Self> {
        let first = places.next()?;
        let [min, max] = places.fold([first; 2], |[min, max], pos| {
            let axes = [0, 1, 2];
            [
                axes.map(|axis| min[axis].min(pos[axis])),
                axes.map(|axis| max[axis].max(pos[axis])),
            ]
        });
        let size = [0, 1, 2].map(|axis| max[axis] - min[axis] + 1);
        Some(Self {
            min,
            size,
            is_part: vec![false; size.iter().product::<i32>() as usize],
        })
    }

    fn index(&self, pos: Pos) -> Option<usize> {
        let [x, y, z] = [0, 1, 2].map(|axis| pos[axis] - self.min[axis]);
        let is_inside = (0..self.size[0]).contains(&x)
            && (0..self.size[1]).contains(&y)
            && (0..self.size[2]).contains(&z);
        is_inside.then(|| ((x * self.size[1] + y) * self.size[2] + z) as usize)
    }

    fn contains(&self, pos: Pos) -> bool {
        self.index(pos).is_some_and(|index| self.is_part[index])
    }

    fn add(&mut self, pos: Pos) {
        if let Some(index) = self.index(pos) {
            self.is_part[index] = true;
        }
    }

    /// All sides of the tree in the order of vanilla
    fn faces(&self) -> Vec<(Pos, Direction)> {
        let mut faces = Vec::new();
        // The axes of the two outer loops and the one of the faces
        for [a, b, along, back, front] in [
            [
                0,
                1,
                2,
                Direction::North as usize,
                Direction::South as usize,
            ],
            [2, 0, 1, Direction::Down as usize, Direction::Up as usize],
            [1, 2, 0, Direction::West as usize, Direction::East as usize],
        ] {
            for first in 0..self.size[a] {
                for second in 0..self.size[b] {
                    let mut was_part = false;
                    for third in 0..=self.size[along] {
                        let mut pos = self.min;
                        pos[a] += first;
                        pos[b] += second;
                        pos[along] += third;
                        let is_part = self.contains(pos);
                        if is_part && !was_part {
                            faces.push((pos, Direction::ALL[back]));
                        }
                        if was_part && !is_part {
                            pos[along] -= 1;
                            faces.push((pos, Direction::ALL[front]));
                        }
                        was_part = is_part;
                    }
                }
            }
        }
        faces
    }
}

/// The distance to the next log. `None` for blocks other than logs and leaves
fn distance(state: BlockState) -> Option<usize> {
    if TAGS.logs.contains(state) {
        return Some(0);
    }
    state.property("distance")?.parse().ok()
}

/// Tells the leaves how far away the logs are, and the neighbors of the tree
/// that it is there.
pub fn finish(area: &mut Area<'_>, parts: [&PlaceSet; 4]) {
    let [roots, logs, leaves, decorations] = parts;
    let all = [roots, logs, leaves, decorations];
    let Some(mut shape) = Shape::around(all.into_iter().flat_map(PlaceSet::iter)) else {
        return;
    };
    for pos in decorations.iter().chain(roots.iter()) {
        shape.add(pos);
    }
    set_distances(area, &mut shape, logs);
    for (pos, side) in shape.faces() {
        let other = step(pos, side, 1);
        for (pos, side, next) in [(pos, side, other), (other, side.opposite(), pos)] {
            let old = area.get(pos);
            let new = react(area, old, pos, side, area.get(next));
            if new != old {
                area.set(pos, new);
            }
        }
    }
}

fn set_distances(area: &mut Area<'_>, shape: &mut Shape, logs: &PlaceSet) {
    let mut found = [(); MAX_DISTANCE].map(|()| PlaceSet::default());
    found[0] = logs.iter().collect();
    let mut nearest = 0;
    while nearest < MAX_DISTANCE {
        let Some(pos) = found[nearest].pop() else {
            nearest += 1;
            continue;
        };
        if shape.index(pos).is_none() {
            continue;
        }
        if nearest != 0 {
            let leaf = area.get(pos);
            if let Some(leaf) = leaf.with("distance", &nearest.to_string()) {
                area.set(pos, leaf);
            }
        }
        shape.add(pos);
        for side in Direction::ALL {
            let pos = add(pos, side.offset());
            if shape.index(pos).is_none() || shape.contains(pos) {
                continue;
            }
            let Some(old) = distance(area.get(pos)) else {
                continue;
            };
            let distance = old.min(nearest + 1);
            if distance < MAX_DISTANCE {
                found[distance].insert(pos);
                nearest = nearest.min(distance);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn every_side_of_a_shape_is_a_face() {
        let places = [[5, 64, 5], [5, 65, 5]];
        let mut shape = Shape::around(places.into_iter()).expect("a shape");
        for pos in places {
            shape.add(pos);
        }
        let faces = shape.faces();
        let expected = [
            (places[0], Direction::North),
            (places[0], Direction::South),
            (places[1], Direction::North),
            (places[1], Direction::South),
            (places[0], Direction::Down),
            (places[1], Direction::Up),
            (places[0], Direction::West),
            (places[0], Direction::East),
            (places[1], Direction::West),
            (places[1], Direction::East),
        ];
        assert_eq!(faces, expected);
    }
}
