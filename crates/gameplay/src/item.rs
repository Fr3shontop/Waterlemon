//! Item stacks.

use std::sync::Arc;

use waterlemon_data::registries::ITEM;
use waterlemon_data::{ITEM_FACTS, ItemFacts};
use waterlemon_nbt::{Compound, Tag};
use waterlemon_protocol::play::ItemStack;

const DAMAGE: &str = "minecraft:damage";

/// Several equal items.
#[derive(Debug, Clone, PartialEq)]
pub struct Stack {
    /// ID in the registry `minecraft:item`, never that of air.
    pub item: u16,
    /// At least 1.
    pub count: u8,
    /// How much a tool or armor is worn out.
    pub damage: u16,
    /// Changed properties that this server does not know. They have no effect,
    /// but are saved again.
    other: Option<Arc<Compound>>,
}

impl Stack {
    /// Returns `None` if there is no such item or no item at all.
    pub fn new(item: u16, count: u8) -> Option<Self> {
        let is_air = item == 0;
        waterlemon_data::item_facts(item)?;
        (!is_air && count > 0).then_some(Self {
            item,
            count,
            damage: 0,
            other: None,
        })
    }

    /// Takes over a stack from a client in creative mode.
    pub fn from_client(stack: ItemStack) -> Option<Self> {
        let new = Self::new(stack.item, stack.count)?;
        let is_valid = new.count <= new.max_count() && stack.damage <= new.facts().max_damage;
        is_valid.then_some(Self {
            damage: stack.damage,
            ..new
        })
    }

    pub fn facts(&self) -> &'static ItemFacts {
        // Stacks are only made of items that exist.
        &ITEM_FACTS[usize::from(self.item)]
    }

    pub fn name(&self) -> &'static str {
        let name = ITEM.entries.get(usize::from(self.item));
        name.copied().unwrap_or_default()
    }

    pub fn max_count(&self) -> u8 {
        self.facts().max_count
    }

    /// Whether the items are equal, so that they can be put together.
    pub fn is_same(&self, other: &Self) -> bool {
        self.item == other.item && self.damage == other.damage && self.other == other.other
    }

    pub fn with_count(&self, count: u8) -> Self {
        Self {
            count,
            ..self.clone()
        }
    }

    /// What clients can see.
    pub fn view(&self) -> ItemStack {
        ItemStack {
            item: self.item,
            count: self.count,
            damage: self.damage,
        }
    }

    /// Uses up a tool or armor. Returns `false` if it breaks.
    pub fn wear(&mut self, amount: u16) -> bool {
        let max = self.facts().max_damage;
        if max == 0 {
            return true;
        }
        self.damage = self.damage.saturating_add(amount);
        self.damage < max
    }

    /// Reads a saved stack. Returns `None` if the item is unknown or a number is
    /// impossible.
    pub fn from_nbt(saved: &Compound) -> Option<Self> {
        let Some(Tag::String(name)) = saved.get("id") else {
            return None;
        };
        let count = match saved.get("count") {
            Some(Tag::Int(count)) => u8::try_from(*count).ok()?,
            _ => 1,
        };
        let mut stack = Self::new(ITEM.id(name)?, count)?;
        if let Some(Tag::Compound(components)) = saved.get("components") {
            let mut other = components.clone();
            if let Some(Tag::Int(damage)) = other.remove(DAMAGE) {
                stack.damage = u16::try_from(damage).ok()?;
            }
            if !other.is_empty() {
                stack.other = Some(Arc::new(other));
            }
        }
        Some(stack)
    }

    pub fn to_nbt(&self) -> Compound {
        let mut saved = Compound::from([
            ("id".into(), Tag::String(self.name().into())),
            ("count".into(), Tag::Int(self.count.into())),
        ]);
        let mut components = self.other.as_deref().cloned().unwrap_or_default();
        if self.damage > 0 {
            components.insert(DAMAGE.into(), Tag::Int(self.damage.into()));
        }
        if !components.is_empty() {
            saved.insert("components".into(), Tag::Compound(components));
        }
        saved
    }
}

/// Removes up to `count` items from a place for a stack.
pub fn take(place: &mut Option<Stack>, count: u8) -> Option<Stack> {
    let stack = place.as_mut()?;
    if count >= stack.count {
        return place.take();
    }
    stack.count -= count;
    (count > 0).then(|| stack.with_count(count))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::testing::stack;

    #[test]
    fn stacks_are_saved_like_in_vanilla() {
        let stone = stack("stone", 3);
        let expected = Compound::from([
            ("id".into(), Tag::String("minecraft:stone".into())),
            ("count".into(), Tag::Int(3)),
        ]);
        assert_eq!(stone.to_nbt(), expected);
        assert_eq!(Stack::from_nbt(&expected), Some(stone));

        // Properties that the server does not know stay.
        let mut saved = Compound::from([("id".into(), Tag::String("minecraft:bow".into()))]);
        let components = Compound::from([
            ("minecraft:damage".into(), Tag::Int(7)),
            ("minecraft:custom_name".into(), Tag::String("x".into())),
        ]);
        saved.insert("components".into(), Tag::Compound(components));
        let bow = Stack::from_nbt(&saved).expect("a bow");
        assert_eq!((bow.count, bow.damage), (1, 7));
        assert!(!bow.is_same(&Stack {
            damage: 7,
            ..stack("bow", 1)
        }));
        saved.insert("count".into(), Tag::Int(1));
        assert_eq!(bow.to_nbt(), saved);
    }

    #[test]
    fn senseless_stacks_are_rejected() {
        assert_eq!(Stack::new(0, 1), None);
        assert_eq!(Stack::new(1, 0), None);
        assert_eq!(Stack::new(u16::MAX, 1), None);
        let item = |id: &str, count| {
            Compound::from([
                ("id".into(), Tag::String(id.into())),
                ("count".into(), Tag::Int(count)),
            ])
        };
        let damaged = |damage| {
            let damage = Compound::from([(DAMAGE.into(), Tag::Int(damage))]);
            let mut item = item("minecraft:bow", 1);
            item.insert("components".into(), Tag::Compound(damage));
            item
        };
        for saved in [
            item("minecraft:unknown", 1),
            item("minecraft:stone", 0),
            item("minecraft:stone", -1),
            item("minecraft:stone", 1000),
            damaged(-1),
            damaged(70_000),
            Compound::new(),
        ] {
            assert_eq!(Stack::from_nbt(&saved), None);
        }

        let stone = stack("stone", 64).view();
        assert!(Stack::from_client(stone).is_some());
        assert_eq!(Stack::from_client(ItemStack { count: 65, ..stone }), None);
        assert_eq!(Stack::from_client(ItemStack { damage: 1, ..stone }), None);
    }

    #[test]
    fn tools_wear_out_and_stones_do_not() {
        let mut shears = stack("shears", 1);
        assert!(shears.wear(237));
        assert!(!shears.wear(1));
        assert!(stack("stone", 1).wear(u16::MAX));
    }

    #[test]
    fn parts_of_stacks_can_be_taken() {
        let mut place = Some(stack("stone", 5));
        assert_eq!(take(&mut place, 0), None);
        assert_eq!(take(&mut place, 2), Some(stack("stone", 2)));
        assert_eq!(place, Some(stack("stone", 3)));
        assert_eq!(take(&mut place, 9), Some(stack("stone", 3)));
        assert_eq!(take(&mut place, 1), None);
    }
}
