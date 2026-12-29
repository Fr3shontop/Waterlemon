//! Collisions of entities with blocks.

use waterlemon_common::{BlockPos, Vec3};
use waterlemon_data::Aabb;
use waterlemon_world::{BlockState, ChunkMap};

/// Boxes that overlap less than this only touch each other.
const TOUCHING: f64 = 1.0e-7;
/// Fences are higher than their block.
const HIGHEST_BLOCK: f64 = 1.5;

/// The box of an entity that stands at `feet`.
pub fn body(feet: Vec3, width: f64, height: f64) -> Aabb {
    let half = width / 2.0;
    Aabb {
        min: [feet.x - half, feet.y, feet.z - half],
        max: [feet.x + half, feet.y + height, feet.z + half],
    }
}

fn parts(vector: Vec3) -> [f64; 3] {
    [vector.x, vector.y, vector.z]
}

pub fn moved(body: &Aabb, by: Vec3) -> Aabb {
    let by = parts(by);
    Aabb {
        min: [0, 1, 2].map(|axis| body.min[axis] + by[axis]),
        max: [0, 1, 2].map(|axis| body.max[axis] + by[axis]),
    }
}

/// Everything that the box touches on its way.
fn stretched(body: &Aabb, way: Vec3) -> Aabb {
    let way = parts(way);
    Aabb {
        min: [0, 1, 2].map(|axis| body.min[axis] + way[axis].min(0.0)),
        max: [0, 1, 2].map(|axis| body.max[axis] + way[axis].max(0.0)),
    }
}

/// Makes the box larger on all sides, or smaller with negative numbers.
pub fn grown(body: &Aabb, by: Vec3) -> Aabb {
    let by = parts(by);
    Aabb {
        min: [0, 1, 2].map(|axis| body.min[axis] - by[axis]),
        max: [0, 1, 2].map(|axis| body.max[axis] + by[axis]),
    }
}

pub fn overlap(a: &Aabb, b: &Aabb) -> bool {
    (0..3).all(|axis| a.min[axis] < b.max[axis] && a.max[axis] > b.min[axis])
}

/// The distance from a point to the nearest point of the box, squared.
pub fn distance_squared(body: &Aabb, point: Vec3) -> f64 {
    let point = parts(point);
    (0..3)
        .map(|axis| (body.min[axis] - point[axis]).max(point[axis] - body.max[axis]))
        .map(|distance| distance.max(0.0).powi(2))
        .sum()
}

/// The blocks that the box touches. Blocks that are not loaded are left out.
pub fn blocks_in<'a>(
    map: &'a ChunkMap,
    area: &Aabb,
) -> impl Iterator<Item = (BlockPos, BlockState)> + use<'a> {
    let corner = |values: [f64; 3]| BlockPos::from(Vec3::new(values[0], values[1], values[2]));
    let (min, max) = (corner(area.min), corner(area.max));
    (min.y..=max.y)
        .flat_map(move |y| (min.z..=max.z).map(move |z| (y, z)))
        .flat_map(move |(y, z)| (min.x..=max.x).map(move |x| BlockPos { x, y, z }))
        .filter_map(move |pos| Some((pos, map.block(pos)?)))
}

/// The parts of a block that stop entities, at its place in the world.
pub fn shape_at(pos: BlockPos, state: BlockState) -> impl Iterator<Item = Aabb> {
    let corner = pos.corner();
    let boxes = state.facts().collision.iter();
    boxes.map(move |part| moved(part, corner))
}

/// Everything in the area that can stop entities, with its block.
pub fn obstacles(map: &ChunkMap, area: &Aabb) -> impl Iterator<Item = (BlockState, Aabb)> {
    let below = Vec3::new(0.0, 1.0 - HIGHEST_BLOCK, 0.0);
    blocks_in(map, &stretched(area, below))
        .flat_map(|(pos, state)| shape_at(pos, state).map(move |part| (state, part)))
        .filter(|(_, part)| overlap(part, area))
}

pub fn is_free(map: &ChunkMap, body: &Aabb) -> bool {
    obstacles(map, body).next().is_none()
}

/// Whether there is something right below the box that carries it.
pub fn is_on_ground(map: &ChunkMap, body: &Aabb) -> bool {
    let feet = Aabb {
        min: [body.min[0], body.min[1] - 0.01, body.min[2]],
        max: [body.max[0], body.min[1], body.max[2]],
    };
    !is_free(map, &feet)
}

/// How far the box can move along one axis.
fn free_way(body: &Aabb, obstacles: &[Aabb], axis: usize, way: f64) -> f64 {
    let mut free = way;
    for obstacle in obstacles {
        let is_beside = (0..3).filter(|other| *other != axis).any(|other| {
            body.max[other] - TOUCHING <= obstacle.min[other]
                || body.min[other] + TOUCHING >= obstacle.max[other]
        });
        if is_beside {
            continue;
        }
        if way > 0.0 {
            let gap = obstacle.min[axis] - body.max[axis];
            if gap >= -TOUCHING {
                free = free.min(gap);
            }
        } else {
            let gap = obstacle.max[axis] - body.min[axis];
            if gap <= TOUCHING {
                free = free.max(gap);
            }
        }
    }
    if free.abs() < TOUCHING { 0.0 } else { free }
}

/// Moves the box until something is in the way, first up or down and then
/// along the longer one of the other two directions.
fn slide(body: &Aabb, obstacles: &[Aabb], way: Vec3) -> Vec3 {
    let mut done = Vec3::ZERO;
    done.y = free_way(body, obstacles, 1, way.y);
    let x = |done| free_way(&moved(body, done), obstacles, 0, way.x);
    let z = |done| free_way(&moved(body, done), obstacles, 2, way.z);
    if way.x.abs() < way.z.abs() {
        done.z = z(done);
        done.x = x(done);
    } else {
        done.x = x(done);
        done.z = z(done);
    }
    done
}

/// Returns how far an entity gets that wants to move by `way`. Like in vanilla,
/// an entity on the ground climbs over everything up to the height `step`.
/// `obstacles` returns what is in its way in an area.
pub fn walk(
    obstacles: impl Fn(&Aabb) -> Vec<Aabb>,
    body: &Aabb,
    way: Vec3,
    step: f64,
    is_on_ground: bool,
) -> Vec3 {
    if way == Vec3::ZERO {
        return way;
    }
    let slid = slide(body, &obstacles(&stretched(body, way)), way);
    let lands = way.y < 0.0 && slid.y != way.y;
    let is_stopped = slid.x != way.x || slid.z != way.z;
    if step <= 0.0 || !is_stopped || !(lands || is_on_ground) {
        return slid;
    }

    let landed = if lands { slid.y } else { 0.0 };
    let ground = moved(body, Vec3::new(0.0, landed, 0.0));
    let around = stretched(&ground, Vec3::new(way.x, step, way.z));
    // The ground itself is one of the obstacles.
    let around = grown(&around, Vec3::new(0.0, 1.0e-5, 0.0));
    let obstacles = obstacles(&around);
    let mut heights: Vec<_> = obstacles
        .iter()
        .flat_map(|obstacle| [obstacle.min[1], obstacle.max[1]])
        .map(|height| height - ground.min[1])
        .filter(|height| (0.0..=step + TOUCHING).contains(height))
        .collect();
    heights.sort_by(f64::total_cmp);
    heights
        .into_iter()
        .map(|height| slide(&ground, &obstacles, Vec3::new(way.x, height, way.z)))
        .find(|climbed| climbed.horizontal_squared() > slid.horizontal_squared())
        .map_or(slid, |climbed| climbed + Vec3::new(0.0, landed, 0.0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liquid {
    Water,
    Lava,
}

/// How deep the lower side of the box is in a liquid.
pub fn depth(map: &ChunkMap, body: &Aabb, liquid: Liquid) -> f64 {
    let amount = |state: BlockState| match liquid {
        Liquid::Water => state.facts().water,
        Liquid::Lava => state.facts().lava,
    };
    let inside = grown(body, Vec3::new(-0.001, -0.001, -0.001));
    blocks_in(map, &inside)
        .filter(|(_, state)| amount(*state) > 0)
        .map(|(pos, state)| {
            // Without air above, the liquid fills the whole block.
            let above = map.block(pos.next(waterlemon_common::Direction::Up));
            let is_full = above.is_some_and(|above| amount(above) > 0);
            let height = if is_full {
                1.0
            } else {
                f64::from(amount(state)) / 9.0
            };
            f64::from(pos.y) + height - body.min[1]
        })
        .fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use proptest::prelude::*;
    use proptest::test_runner::TestRunner;

    use super::*;
    use crate::testing::{state, world};

    const PLAYER: (f64, f64) = (0.6, 1.8);
    const STEP: f64 = 0.6;

    fn floor(name: &str) -> Vec<(BlockPos, &str)> {
        (-2..6)
            .flat_map(|x| (-2..3).map(move |z| (BlockPos::new(x, 0, z), name)))
            .collect()
    }

    fn walk(map: &ChunkMap, body: &Aabb, way: Vec3, step: f64, is_on_ground: bool) -> Vec3 {
        let around = |area: &Aabb| obstacles(map, area).map(|(_, part)| part).collect();
        super::walk(around, body, way, step, is_on_ground)
    }

    fn standing(x: f64, y: f64, z: f64) -> Aabb {
        body(Vec3::new(x, y, z), PLAYER.0, PLAYER.1)
    }

    fn assert_near(a: Vec3, b: Vec3) {
        assert!((a - b).length_squared() < 1e-12, "{a:?} is not {b:?}");
    }

    #[test]
    fn walls_and_floors_stop_a_body() {
        let mut blocks = floor("stone");
        blocks.push((BlockPos::new(2, 1, 0), "stone"));
        blocks.push((BlockPos::new(2, 2, 0), "stone"));
        let map = world(&blocks);
        let body = standing(0.5, 1.0, 0.5);
        assert!(is_free(&map, &body));
        assert!(is_on_ground(&map, &body));
        assert!(!is_on_ground(&map, &standing(0.5, 1.02, 0.5)));

        // Falls on the floor and stops at the wall.
        let way = Vec3::new(5.0, -0.1, 0.1);
        assert_near(walk(&map, &body, way, STEP, true), Vec3::new(1.2, 0.0, 0.1));
        // Nothing is in the way above and beside the wall.
        let way = Vec3::new(5.0, 0.0, 0.0);
        assert_near(walk(&map, &standing(0.5, 3.0, 0.5), way, STEP, true), way);
        assert_near(walk(&map, &standing(0.5, 1.0, 1.3), way, STEP, true), way);
        // A body that already is in a block can leave it.
        let inside = standing(2.5, 1.0, 0.5);
        assert!(!is_free(&map, &inside));
        assert_near(walk(&map, &inside, way, STEP, true), way);
    }

    #[test]
    fn low_blocks_are_climbed_only_from_the_ground() {
        for (name, height) in [
            ("oak_slab[type=bottom]", Some(0.5)),
            ("oak_stairs[facing=east]", Some(0.5)),
            ("white_carpet", Some(1.0 / 16.0)),
            ("stone", None),
            ("oak_fence", None),
        ] {
            let mut blocks = floor("stone");
            blocks.push((BlockPos::new(1, 1, 0), name));
            let map = world(&blocks);
            let way = Vec3::new(0.4, 0.0, 0.0);
            let result = walk(&map, &standing(0.5, 1.0, 0.5), way, STEP, true);
            let expected = match height {
                Some(height) => Vec3::new(0.4, height, 0.0),
                // The post of a fence is in the middle of its block.
                None if name == "oak_fence" => Vec3::new(0.4, 0.0, 0.0),
                None => Vec3::new(0.2, 0.0, 0.0),
            };
            assert_near(result, expected);
            let in_the_air = walk(&map, &standing(0.5, 1.02, 0.5), way, STEP, false);
            let is_stopped = in_the_air.x < way.x;
            assert_eq!(is_stopped, name != "oak_fence", "{name}");
        }
    }

    #[test]
    fn fences_are_higher_than_a_block() {
        let mut blocks = floor("stone");
        blocks.push((BlockPos::new(1, 1, 0), "oak_fence[north=true,south=true]"));
        let map = world(&blocks);
        let way = Vec3::new(2.0, 0.0, 0.0);
        let over = |y| walk(&map, &standing(0.5, y, 0.5), way, STEP, false).x;
        assert!(over(2.4) < 1.0);
        assert_eq!(over(2.5), 2.0);
        assert!(is_on_ground(&map, &standing(1.5, 2.5, 0.5)));
    }

    #[test]
    fn depth_is_measured_from_the_feet() {
        let map = world(&[
            (BlockPos::new(0, 0, 0), "water"),
            (BlockPos::new(0, 1, 0), "water"),
            (BlockPos::new(3, 0, 0), "lava[level=4]"),
        ]);
        let depth = |x, y, liquid| depth(&map, &standing(x, y, 0.5), liquid);
        assert!((depth(0.5, 0.5, Liquid::Water) - (1.5 - 1.0 / 9.0)).abs() < 1e-9);
        assert_eq!(depth(0.5, 0.5, Liquid::Lava), 0.0);
        assert_eq!(depth(0.5, 2.0, Liquid::Water), 0.0);
        assert!((depth(3.5, 0.0, Liquid::Lava) - 4.0 / 9.0).abs() < 1e-9);
        assert!(depth(3.5, 0.6, Liquid::Lava) <= 0.0);
    }

    #[test]
    fn distances_are_measured_to_the_nearest_point() {
        let body = standing(0.0, 0.0, 0.0);
        assert_eq!(distance_squared(&body, Vec3::new(0.1, 1.0, 0.2)), 0.0);
        let distance = distance_squared(&body, Vec3::new(1.3, 3.8, 0.0));
        assert!((distance - 5.0).abs() < 1e-9);
    }

    /// Whatever the way is, a free body never ends up in a block.
    #[test]
    fn a_free_body_stays_free() {
        let names = [
            "stone",
            "oak_slab",
            "oak_stairs",
            "oak_fence",
            "lantern",
            "anvil",
        ];
        let block = (-2..3_i32, 0..4_i32, -2..3_i32, 0..names.len());
        let blocks = proptest::collection::vec(block, 0..40);
        let start = (-2.0..2.0_f64, 0.0..4.0_f64, -2.0..2.0_f64);
        let way = (-3.0..3.0_f64, -3.0..3.0_f64, -3.0..3.0_f64);
        let map = RefCell::new(world(&[]));
        let strategy = (blocks, start, way, any::<bool>());
        let result = TestRunner::default().run(&strategy, |(blocks, start, way, on_ground)| {
            let mut map = map.borrow_mut();
            for (x, y, z, name) in &blocks {
                map.set_block(BlockPos::new(*x, *y, *z), state(names[*name]));
            }
            let body = standing(start.0, start.1, start.2);
            let was_free = is_free(&map, &body);
            let way = Vec3::new(way.0, way.1, way.2);
            let result = walk(&map, &body, way, STEP, on_ground);
            let end = grown(&moved(&body, result), Vec3::new(-1e-6, -1e-6, -1e-6));
            let is_free = is_free(&map, &end);
            for (x, y, z, _) in blocks {
                map.set_block(BlockPos::new(x, y, z), BlockState::AIR);
            }
            prop_assume!(was_free);
            prop_assert!(is_free);
            prop_assert!(result.x.abs() <= way.x.abs() + 1e-9);
            prop_assert!(result.z.abs() <= way.z.abs() + 1e-9);
            Ok(())
        });
        if let Err(error) = result {
            panic!("{error}");
        }
    }
}
