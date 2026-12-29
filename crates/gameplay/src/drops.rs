//! What blocks leave behind when they break.

use waterlemon_common::Random;
use waterlemon_data::{Amount, Condition, Count};
use waterlemon_world::BlockState;

use crate::item::Stack;

/// The items of a broken block. Whether the tool is good enough for the block
/// at all is checked before.
pub fn drops(state: BlockState, tool: Option<&Stack>, random: &mut Random) -> Vec<Stack> {
    let mut stacks = Vec::new();
    for pool in waterlemon_data::block_drops(state.block_id()) {
        let mut is_met = |condition: &Condition| is_met(condition, state, tool, random);
        let Some(drop) = pool
            .iter()
            .find(|drop| drop.conditions.iter().all(&mut is_met))
        else {
            continue;
        };
        let mut count = 1;
        for (conditions, change) in drop.counts {
            if !conditions
                .iter()
                .all(|condition| self::is_met(condition, state, tool, random))
            {
                continue;
            }
            count = match change {
                Count::Set(amount) => number(amount, random),
                Count::Add(amount) => count + number(amount, random),
                Count::Limit(low, high) => count.max(*low).min(*high),
            };
        }
        let count = u8::try_from(count.clamp(0, u8::MAX.into())).unwrap_or(0);
        stacks.extend(Stack::new(drop.item, count));
    }
    stacks
}

fn is_met(
    condition: &Condition,
    state: BlockState,
    tool: Option<&Stack>,
    random: &mut Random,
) -> bool {
    match condition {
        Condition::Never => false,
        Condition::State(name, value) => state.property(name) == Some(value),
        Condition::Chance(chance) => random.fraction() < *chance,
        Condition::Tool(items) => tool.is_some_and(|tool| items.binary_search(&tool.item).is_ok()),
        Condition::Not(conditions) => !conditions
            .iter()
            .all(|condition| is_met(condition, state, tool, random)),
        Condition::Any(lists) => lists.iter().any(|conditions| {
            conditions
                .iter()
                .all(|condition| is_met(condition, state, tool, random))
        }),
    }
}

fn number(amount: &Amount, random: &mut Random) -> i32 {
    match amount {
        Amount::Fixed(number) => *number,
        Amount::Uniform(low, high) => random.between(*low, *high),
        Amount::Binomial(tries, chance) => {
            let hits = (0..*tries).filter(|_| random.fraction() < *chance).count();
            i32::try_from(hits).unwrap_or(i32::MAX)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{stack, state};

    fn of(block: &str, tool: Option<&str>, seed: u64) -> Vec<(&'static str, u8)> {
        let tool = tool.map(|name| stack(name, 1));
        let drops = drops(state(block), tool.as_ref(), &mut Random::new(seed));
        let short = |stack: Stack| (&stack.name()["minecraft:".len()..], stack.count);
        drops.into_iter().map(short).collect()
    }

    /// The numbers of dropped items for many seeds: how often each one appears.
    fn counts(block: &str, tool: Option<&str>, item: &str) -> Vec<usize> {
        let mut found = Vec::new();
        for seed in 0..2000 {
            let drops = of(block, tool, seed);
            let count = drops
                .iter()
                .filter(|(name, _)| *name == item)
                .map(|(_, count)| usize::from(*count))
                .sum();
            if found.len() <= count {
                found.resize(count + 1, 0);
            }
            found[count] += 1;
        }
        found
    }

    #[test]
    fn blocks_drop_items_that_depend_on_their_state_and_the_tool() {
        assert_eq!(of("dirt", None, 1), [("dirt", 1)]);
        assert_eq!(of("stone", None, 1), [("cobblestone", 1)]);
        assert_eq!(of("oak_slab", None, 1), [("oak_slab", 1)]);
        assert_eq!(of("oak_slab[type=double]", None, 1), [("oak_slab", 2)]);
        assert_eq!(of("oak_door[half=lower]", None, 1), [("oak_door", 1)]);
        assert_eq!(of("oak_door[half=upper]", None, 1), []);
        assert_eq!(of("short_grass", Some("shears"), 1), [("short_grass", 1)]);
        assert_eq!(of("candle[candles=3]", None, 1), [("candle", 3)]);
        assert_eq!(of("snow[layers=3]", None, 1), [("snowball", 3)]);
        assert_eq!(of("bedrock", None, 1), []);
        assert_eq!(of("glass", None, 1), []);
        assert_eq!(of("air", None, 1), []);
    }

    #[test]
    fn numbers_of_items_are_random() {
        // Two to five pieces of redstone with the same chance
        let redstone = counts("redstone_ore", Some("iron_pickaxe"), "redstone");
        assert!(
            redstone.len() == 6 && redstone[..4] == [0; 4],
            "{redstone:?}"
        );
        assert!(redstone[4..].iter().all(|count| *count > 800));
        // One seed in eight blocks of grass
        let seeds = counts("short_grass", None, "wheat_seeds");
        assert!(
            seeds.len() == 2 && (200..300).contains(&seeds[1]),
            "{seeds:?}"
        );
        // Gravel leaves a flint in one of ten cases, otherwise itself.
        let flint = counts("gravel", None, "flint");
        assert!((150..250).contains(&flint[1]), "{flint:?}");
        assert_eq!(counts("gravel", None, "gravel"), [flint[1], flint[0]]);
        // Ripe carrots: one carrot and one more in four of seven tries, twice
        // plus an additional one.
        let carrots = counts("carrots[age=7]", None, "carrot");
        assert!(carrots.len() > 3 && carrots[0] == 0, "{carrots:?}");
    }
}
