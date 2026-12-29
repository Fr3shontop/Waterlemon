//! The order in which the features of a step are placed. It must be the same in
//! every biome, because their random numbers depend on it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::worldgen::WorldgenError;

/// The step of a feature, and when it was found first
type Node = (usize, usize);

struct Search {
    /// The features that some biome has directly after a feature
    next: BTreeMap<Node, BTreeSet<Node>>,
    /// Finished features: always after all that follow them
    sorted: Vec<Node>,
    done: BTreeSet<Node>,
    open: BTreeSet<Node>,
}

impl Search {
    fn visit(&mut self, node: Node) -> Result<(), WorldgenError> {
        if self.done.contains(&node) {
            return Ok(());
        }
        if !self.open.insert(node) {
            return Err(WorldgenError::Invalid("features without a common order"));
        }
        for next in self.next.get(&node).cloned().unwrap_or_default() {
            self.visit(next)?;
        }
        self.open.remove(&node);
        self.done.insert(node);
        self.sorted.push(node);
        Ok(())
    }
}

/// Sorts the features of all biomes for every step. A biome has a list of names
/// for each step.
pub fn sort<'a>(biomes: &[&'a [Vec<String>]]) -> Result<Vec<Vec<&'a str>>, WorldgenError> {
    let mut numbers = HashMap::new();
    let mut names = Vec::new();
    let mut next = BTreeMap::<Node, BTreeSet<Node>>::new();
    for steps in biomes {
        let mut previous = None;
        for (step, features) in steps.iter().enumerate() {
            for name in features {
                let number = *numbers.entry(name.as_str()).or_insert_with(|| {
                    names.push(name.as_str());
                    names.len() - 1
                });
                let node = (step, number);
                next.entry(node).or_default();
                if let Some(previous) = previous.replace(node) {
                    next.entry(previous).or_default().insert(node);
                }
            }
        }
    }
    let nodes = next.keys().copied().collect::<Vec<_>>();
    let mut search = Search {
        next,
        sorted: Vec::new(),
        done: BTreeSet::new(),
        open: BTreeSet::new(),
    };
    for node in nodes {
        search.visit(node)?;
    }
    let count = biomes.iter().map(|steps| steps.len()).max().unwrap_or(0);
    let mut steps = vec![Vec::new(); count];
    for (step, number) in search.sorted.into_iter().rev() {
        steps[step].push(names[number]);
    }
    Ok(steps)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn steps(steps: &[&[&str]]) -> Vec<Vec<String>> {
        let names = |step: &&[&str]| step.iter().map(|name| (*name).to_owned()).collect();
        steps.iter().map(names).collect()
    }

    #[test]
    fn every_biome_keeps_its_order() {
        let first = steps(&[&["ore", "gem"], &["tree"]]);
        let second = steps(&[&["clay", "gem"], &[], &["ice"]]);
        let sorted = sort(&[&first, &second]).expect("an order");
        assert_eq!(
            sorted,
            [vec!["clay", "ore", "gem"], vec!["tree"], vec!["ice"]]
        );
    }

    #[test]
    fn biomes_that_disagree_are_an_error() {
        let first = steps(&[&["ore", "gem"]]);
        let second = steps(&[&["gem", "ore"]]);
        assert!(sort(&[&first, &second]).is_err());
    }
}
