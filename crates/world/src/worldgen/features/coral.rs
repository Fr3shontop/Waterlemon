//! Corals in warm oceans. They consist of many small features.

use waterlemon_common::Direction;

use super::area::{Pos, above, step};
use super::multiface::shuffle;
use super::plants::HORIZONTAL;
use super::{Link, Placed, Site};

/// A stem with some branches
pub fn place_tree(block: &Link<Placed>, site: &mut Site<'_>, mut pos: Pos) {
    for _ in 0..site.random.below(3) + 1 {
        if !block.place(site, pos) {
            return;
        }
        pos = above(pos);
    }
    let count = site.random.below(3) + 2;
    let mut sides = HORIZONTAL;
    shuffle(&mut sides, &mut site.random);
    for side in sides.into_iter().take(count as usize) {
        let mut pos = step(pos, side, 1);
        let mut length = 0;
        for index in 0..site.random.below(5) + 2 {
            if !block.place(site, pos) {
                break;
            }
            length += 1;
            pos = above(pos);
            if index == 0 || (length >= 2 && site.random.float() < 0.25) {
                pos = step(pos, side, 1);
                length = 0;
            }
        }
    }
}

/// Branches that all bend in the same direction
pub fn place_claw(block: &Link<Placed>, site: &mut Site<'_>, start: Pos) -> bool {
    if !block.place(site, start) {
        return false;
    }
    let front = HORIZONTAL[site.random.below(4) as usize];
    let count = site.random.below(2) + 2;
    let right = front.clockwise();
    let mut sides = [front, right, right.opposite()];
    shuffle(&mut sides, &mut site.random);
    for side in sides.into_iter().take(count as usize) {
        let sideways = site.random.below(2) + 1;
        let mut pos = step(start, side, 1);
        let (direction, forwards) = if side == front {
            (front, site.random.below(3) + 2)
        } else {
            pos = above(pos);
            let direction = [side, Direction::Up][site.random.below(2) as usize];
            (direction, site.random.below(3) + 3)
        };
        for _ in 0..sideways {
            if !block.place(site, pos) {
                break;
            }
            pos = step(pos, direction, 1);
        }
        pos = above(step(pos, direction, -1));
        for _ in 0..forwards {
            pos = step(pos, front, 1);
            if !block.place(site, pos) {
                break;
            }
            if site.random.float() < 0.25 {
                pos = above(pos);
            }
        }
    }
    true
}
