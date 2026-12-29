//! The inventory of a player and what clicks do with it.

use std::ops::Range;

use waterlemon_data::EquipmentSlot;
use waterlemon_nbt::{Compound, Tag};
use waterlemon_protocol::play::{Click, ClickKind, Clientbound, ExpectedStack, ItemStack};

use crate::item::{Stack, take};

/// The slots of the inventory window: first the result of crafting and four
/// slots for crafting, then these.
const SLOTS: usize = 46;
const ARMOR: Range<usize> = 5..9;
const MAIN: Range<usize> = 9..36;
const HOTBAR: Range<usize> = 36..45;
const OFF_HAND: usize = 45;

/// The slot number of a click outside of the window.
const OUTSIDE: i16 = -999;
/// Numbers of the changes of a window are at most this large.
const MAX_STATE: i32 = 0x7FFF;

/// The names of the armor slots and the off hand in saved players.
const EQUIPMENT: [(&str, usize); 5] = [
    ("head", 5),
    ("chest", 6),
    ("legs", 7),
    ("feet", 8),
    ("offhand", OFF_HAND),
];

pub struct Inventory {
    /// In the order of the inventory window.
    slots: [Option<Stack>; SLOTS],
    /// The stack at the mouse cursor
    cursor: Option<Stack>,
    /// The held slot of the hotbar, from 0 to 8.
    selected: u8,
    drag: Option<Drag>,
}

/// The mouse moves over several slots with a pressed button.
struct Drag {
    button: DragButton,
    slots: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragButton {
    /// Spreads the whole stack.
    Left,
    /// Puts one item in every slot.
    Right,
    /// Fills every slot, only in creative mode.
    Middle,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            slots: [const { None }; SLOTS],
            cursor: None,
            selected: 0,
            drag: None,
        }
    }
}

/// Where a player wears an item.
fn place_of(stack: &Stack) -> Option<usize> {
    stack.facts().slot.map(|slot| match slot {
        EquipmentSlot::Head => 5,
        EquipmentSlot::Chest => 6,
        EquipmentSlot::Legs => 7,
        EquipmentSlot::Feet => 8,
        EquipmentSlot::OffHand => OFF_HAND,
    })
}

/// Whether a player can put the stack in the slot.
fn accepts(slot: usize, stack: &Stack) -> bool {
    match slot {
        0 => false,
        slot if ARMOR.contains(&slot) => place_of(stack) == Some(slot),
        _ => true,
    }
}

/// The most items of this kind in the slot.
fn limit(slot: usize, stack: &Stack) -> u8 {
    if ARMOR.contains(&slot) {
        1
    } else {
        stack.max_count()
    }
}

impl Inventory {
    pub fn selected(&self) -> u8 {
        self.selected
    }

    /// Holds another slot of the hotbar. Returns `false` if there is none.
    pub fn select(&mut self, slot: u16) -> bool {
        let slot = u8::try_from(slot).ok();
        let slot = slot.filter(|slot| usize::from(*slot) < HOTBAR.len());
        self.selected = slot.unwrap_or(self.selected);
        slot.is_some()
    }

    fn hand_slot(&self, is_off_hand: bool) -> usize {
        if is_off_hand {
            OFF_HAND
        } else {
            HOTBAR.start + usize::from(self.selected)
        }
    }

    pub fn hand(&self, is_off_hand: bool) -> Option<&Stack> {
        self.slots[self.hand_slot(is_off_hand)].as_ref()
    }

    pub fn hand_mut(&mut self, is_off_hand: bool) -> &mut Option<Stack> {
        &mut self.slots[self.hand_slot(is_off_hand)]
    }

    pub fn swap_hands(&mut self) {
        let main_hand = self.hand_slot(false);
        self.slots.swap(main_hand, OFF_HAND);
    }

    pub fn armor(&self) -> &[Option<Stack>] {
        &self.slots[ARMOR]
    }

    /// Both hands and the armor from the feet to the head
    fn equipment_slots(&self) -> [usize; 6] {
        [self.hand_slot(false), OFF_HAND, 8, 7, 6, 5]
    }

    /// What others see: both hands and the armor from the feet to the head.
    pub fn equipment(&self) -> [Option<ItemStack>; 6] {
        self.equipment_slots().map(|slot| self.view(slot))
    }

    /// One of the places of [`Self::equipment`].
    pub fn equipment_mut(&mut self, slot: u8) -> Option<&mut Option<Stack>> {
        let slot = *self.equipment_slots().get(usize::from(slot))?;
        self.slots.get_mut(slot)
    }

    fn view(&self, slot: usize) -> Option<ItemStack> {
        self.slots[slot].as_ref().map(Stack::view)
    }

    /// Replaces a slot. Returns `false` if there is no such slot that a player
    /// can fill.
    pub fn set(&mut self, slot: i16, stack: Option<Stack>) -> bool {
        let slot = usize::try_from(slot).ok().filter(|slot| *slot > 0);
        let Some(place) = slot.and_then(|slot| self.slots.get_mut(slot)) else {
            return false;
        };
        *place = stack;
        true
    }

    /// Puts a stack where it fits. Returns the rest.
    pub fn add(&mut self, mut stack: Stack) -> Option<Stack> {
        let hands = [self.hand_slot(false), OFF_HAND];
        let others = HOTBAR.chain(MAIN);
        for slot in hands.into_iter().chain(others.clone()) {
            if self.fill(slot, &mut stack) {
                return None;
            }
        }
        for slot in others {
            if self.slots[slot].is_none() {
                self.slots[slot] = Some(stack);
                return None;
            }
        }
        Some(stack)
    }

    /// Adds items to a slot with equal ones. Returns whether all are gone.
    fn fill(&mut self, slot: usize, stack: &mut Stack) -> bool {
        let limit = limit(slot, stack);
        if let Some(place) = &mut self.slots[slot]
            && place.is_same(stack)
        {
            let moved = limit.saturating_sub(place.count).min(stack.count);
            place.count += moved;
            stack.count -= moved;
        }
        stack.count == 0
    }

    /// Puts everything from the crafting slots and the cursor back. Returns
    /// what does not fit.
    pub fn close(&mut self) -> Vec<Stack> {
        self.drag = None;
        let mut stacks = vec![self.cursor.take()];
        stacks.extend(self.slots[..ARMOR.start].iter_mut().map(Option::take));
        let stacks = stacks.into_iter().flatten();
        stacks.filter_map(|stack| self.add(stack)).collect()
    }

    pub fn take_all(&mut self) -> Vec<Stack> {
        self.drag = None;
        let slots = self.slots.iter_mut().chain([&mut self.cursor]);
        slots.filter_map(Option::take).collect()
    }

    /// Does what the official client does with a click. Returns the items that
    /// the player throws away.
    pub fn click(&mut self, click: &Click, is_creative: bool) -> Vec<Stack> {
        let slot = usize::try_from(click.slot).ok();
        let slot = slot.filter(|slot| *slot < SLOTS);
        if click.kind == ClickKind::Drag {
            self.drag(slot, click.button, is_creative);
            return Vec::new();
        }
        if self.drag.take().is_some() {
            // The click only ends the unfinished movement.
            return Vec::new();
        }

        let is_right = click.button == 1;
        let has_button = matches!(click.button, 0 | 1);
        match (click.kind, slot) {
            (ClickKind::Pickup | ClickKind::QuickMove, None)
                if click.slot == OUTSIDE && has_button =>
            {
                let count = if is_right { 1 } else { u8::MAX };
                return take(&mut self.cursor, count).into_iter().collect();
            }
            (ClickKind::Pickup, Some(slot)) if has_button => self.pick_up(slot, is_right),
            (ClickKind::QuickMove, Some(slot)) if has_button => self.move_away(slot),
            (ClickKind::Swap, Some(slot)) => {
                let other = match click.button {
                    key @ 0..=8 => HOTBAR.start + key as usize,
                    40 => OFF_HAND,
                    _ => return Vec::new(),
                };
                let rest = self.swap(slot, other);
                return rest.filter(|_| !is_creative).into_iter().collect();
            }
            (ClickKind::Clone, Some(slot)) if is_creative && self.cursor.is_none() => {
                let stack = self.slots[slot].as_ref();
                self.cursor = stack.map(|stack| stack.with_count(stack.max_count()));
            }
            (ClickKind::Throw, Some(slot)) if self.cursor.is_none() => {
                let count = if click.button == 0 { 1 } else { u8::MAX };
                return take(&mut self.slots[slot], count).into_iter().collect();
            }
            (ClickKind::PickupAll, Some(slot)) => self.collect(slot, click.button != 0),
            _ => {}
        }
        Vec::new()
    }

    /// A normal click: takes, puts or exchanges. The right button takes half
    /// of a stack and puts one item.
    fn pick_up(&mut self, slot: usize, is_right: bool) {
        let place = &mut self.slots[slot];
        let Some(mut cursor) = self.cursor.take() else {
            let count = place.as_ref().map_or(0, |stack| stack.count);
            let count = if is_right { count.div_ceil(2) } else { count };
            self.cursor = take(place, count);
            return;
        };
        let limit = limit(slot, &cursor);
        if accepts(slot, &cursor) {
            match place {
                Some(stack) if !stack.is_same(&cursor) => {
                    if cursor.count <= limit {
                        std::mem::swap(stack, &mut cursor);
                    }
                }
                _ => {
                    let present = place.as_ref().map_or(0, |stack| stack.count);
                    let wanted = if is_right { 1 } else { cursor.count };
                    let moved = wanted.min(limit.saturating_sub(present));
                    if moved > 0 {
                        *place = Some(cursor.with_count(present + moved));
                        cursor.count -= moved;
                    }
                }
            }
        }
        self.cursor = (cursor.count > 0).then_some(cursor);
    }

    /// Moves a stack to the other part of the window.
    fn move_away(&mut self, slot: usize) {
        while let Some(mut stack) = self.slots[slot].clone() {
            let before = stack.count;
            let target = match place_of(&stack) {
                _ if slot < MAIN.start => MAIN.start..HOTBAR.end,
                Some(place) if self.slots[place].is_none() => place..place + 1,
                _ if MAIN.contains(&slot) => HOTBAR,
                _ if HOTBAR.contains(&slot) => MAIN,
                _ => MAIN.start..HOTBAR.end,
            };
            let is_done = target.clone().any(|slot| self.fill(slot, &mut stack));
            let free = target
                .into_iter()
                .find(|slot| self.slots[*slot].is_none() && accepts(*slot, &stack));
            if !is_done && let Some(free) = free {
                let moved = stack.count.min(limit(free, &stack));
                self.slots[free] = Some(stack.with_count(moved));
                stack.count -= moved;
            }
            let is_stuck = stack.count == before;
            self.slots[slot] = (stack.count > 0).then_some(stack);
            if is_stuck {
                break;
            }
        }
    }

    /// Exchanges a slot with one of the hotbar or the off hand. Returns what
    /// does not fit anywhere.
    fn swap(&mut self, slot: usize, other: usize) -> Option<Stack> {
        let Some(source) = &self.slots[other] else {
            self.slots.swap(slot, other);
            return None;
        };
        let limit = limit(slot, source);
        if slot == other || !accepts(slot, source) {
            None
        } else if source.count > limit {
            let part = take(&mut self.slots[other], limit);
            let old = std::mem::replace(&mut self.slots[slot], part);
            old.and_then(|old| self.add(old))
        } else {
            self.slots.swap(slot, other);
            None
        }
    }

    /// A double click: fills the stack at the cursor with equal items, first
    /// from stacks that are not full.
    fn collect(&mut self, slot: usize, is_backwards: bool) {
        let Some(cursor) = &mut self.cursor else {
            return;
        };
        if self.slots[slot].is_some() {
            return;
        }
        let mut order: Vec<_> = (0..SLOTS).collect();
        if is_backwards {
            order.reverse();
        }
        for takes_full_ones in [false, true] {
            for slot in &order {
                let place = &mut self.slots[*slot];
                let is_wanted = place.as_ref().is_some_and(|stack| {
                    stack.is_same(cursor) && (takes_full_ones || stack.count < stack.max_count())
                });
                if is_wanted {
                    let free = cursor.max_count().saturating_sub(cursor.count);
                    let taken = take(place, free);
                    cursor.count += taken.map_or(0, |stack| stack.count);
                }
            }
        }
    }

    /// One of the packets that describe the movement of the mouse: the start,
    /// a slot or the end.
    fn drag(&mut self, slot: Option<usize>, button: i8, is_creative: bool) {
        let drag = self.drag.take();
        let Some(cursor) = &self.cursor else {
            return;
        };
        match (button & 3, drag) {
            (0, None) => {
                let button = match button >> 2 & 3 {
                    0 => DragButton::Left,
                    1 => DragButton::Right,
                    2 if is_creative => DragButton::Middle,
                    _ => return,
                };
                let slots = Vec::new();
                self.drag = Some(Drag { button, slots });
            }
            (1, Some(mut drag)) => {
                let count = usize::from(cursor.count);
                if let Some(slot) = slot
                    && !drag.slots.contains(&slot)
                    && self.can_drag_to(slot, cursor)
                    && (drag.button == DragButton::Middle || count > drag.slots.len())
                {
                    drag.slots.push(slot);
                }
                self.drag = Some(drag);
            }
            (2, Some(drag)) => match (&drag.slots[..], drag.button) {
                ([], _) | ([_], DragButton::Middle) => {}
                ([slot], button) => self.pick_up(*slot, button == DragButton::Right),
                _ => self.spread(&drag),
            },
            _ => {}
        }
    }

    fn can_drag_to(&self, slot: usize, stack: &Stack) -> bool {
        let place = self.slots[slot].as_ref();
        accepts(slot, stack) && place.is_none_or(|place| place.is_same(stack))
    }

    /// Spreads the stack at the cursor over several slots.
    fn spread(&mut self, drag: &Drag) {
        let Some(cursor) = self.cursor.take() else {
            return;
        };
        let share = match drag.button {
            DragButton::Left => usize::from(cursor.count) / drag.slots.len(),
            DragButton::Right => 1,
            DragButton::Middle => cursor.max_count().into(),
        };
        let mut rest = i32::from(cursor.count);
        for slot in &drag.slots {
            let present = self.slots[*slot].as_ref().map_or(0, |stack| stack.count);
            let wanted = usize::from(present) + share;
            let count = u8::try_from(wanted).unwrap_or(u8::MAX);
            let count = count.min(limit(*slot, &cursor)).max(present);
            rest -= i32::from(count - present);
            self.slots[*slot] = Some(cursor.with_count(count));
        }
        let rest = u8::try_from(rest).unwrap_or(0);
        self.cursor = (rest > 0).then(|| cursor.with_count(rest));
    }

    /// Takes the inventory out of a saved player. Whatever this server does not
    /// know stays there.
    pub fn take_from(saved: &mut Compound) -> Self {
        let mut inventory = Self::default();
        if let Some(Tag::Int(selected)) = saved.remove("SelectedItemSlot") {
            inventory.select(u16::try_from(selected).unwrap_or_default());
        }
        let mut take = |slot: usize, stack: &Tag| {
            let stack = match stack {
                Tag::Compound(stack) => Stack::from_nbt(stack),
                _ => None,
            };
            let is_known = stack.is_some();
            if is_known {
                inventory.slots[slot] = stack;
            }
            is_known
        };
        if let Some(Tag::List(stacks)) = saved.get_mut("Inventory") {
            stacks.retain(|stack| {
                let slot = match stack {
                    Tag::Compound(stack) => stack.get("Slot"),
                    _ => None,
                };
                let slot = match slot {
                    Some(Tag::Byte(slot @ 0..=8)) => HOTBAR.start + *slot as usize,
                    Some(Tag::Byte(slot @ 9..=35)) => *slot as usize,
                    _ => return true,
                };
                !take(slot, stack)
            });
            if stacks.is_empty() {
                saved.remove("Inventory");
            }
        }
        if let Some(Tag::Compound(equipment)) = saved.get_mut("equipment") {
            equipment.retain(|name, stack| {
                let slot = EQUIPMENT.iter().find(|(known, _)| known == name);
                !slot.is_some_and(|(_, slot)| take(*slot, stack))
            });
            if equipment.is_empty() {
                saved.remove("equipment");
            }
        }
        inventory
    }

    /// Adds the inventory to a saved player.
    pub fn save(&self, saved: &mut Compound) {
        let stacks = MAIN.chain(HOTBAR).filter_map(|slot| {
            let mut stack = self.slots[slot].as_ref()?.to_nbt();
            let slot = if HOTBAR.contains(&slot) {
                slot - HOTBAR.start
            } else {
                slot
            };
            stack.insert("Slot".into(), Tag::Byte(slot as i8));
            Some(Tag::Compound(stack))
        });
        let list = saved.entry("Inventory".into());
        if let Tag::List(list) = list.or_insert_with(|| Tag::List(Vec::new())) {
            list.extend(stacks);
        }
        let equipment = EQUIPMENT.into_iter().filter_map(|(name, slot)| {
            let stack = self.slots[slot].as_ref()?;
            Some((name.into(), Tag::Compound(stack.to_nbt())))
        });
        let map = saved.entry("equipment".into());
        if let Tag::Compound(map) = map.or_insert_with(|| Tag::Compound(Compound::new())) {
            map.extend(equipment);
        }
        saved.insert("SelectedItemSlot".into(), Tag::Int(self.selected.into()));
    }
}

/// What a client believes to be in its inventory.
pub struct ShownInventory {
    /// `None` if it is wrong or not known.
    slots: [Option<Option<ItemStack>>; SLOTS],
    cursor: Option<Option<ItemStack>>,
    /// The number of the last change.
    state: i32,
    needs_everything: bool,
}

impl Default for ShownInventory {
    fn default() -> Self {
        Self {
            slots: [None; SLOTS],
            cursor: None,
            state: 0,
            needs_everything: true,
        }
    }
}

impl ShownInventory {
    /// Remembers what the client shows after a click that `inventory` already
    /// contains.
    pub fn clicked(&mut self, inventory: &Inventory, click: &Click) {
        self.needs_everything |= click.state != self.state;
        let check = |expected, real| ExpectedStack::matches(expected, real).then_some(real);
        for (slot, expected) in &click.changed {
            let slot = usize::try_from(*slot).ok().filter(|slot| *slot < SLOTS);
            if let Some(slot) = slot {
                self.slots[slot] = check(*expected, inventory.view(slot));
            }
        }
        let cursor = inventory.cursor.as_ref().map(Stack::view);
        self.cursor = check(click.cursor, cursor);
    }

    /// The client shows a slot that the player has changed in creative mode.
    pub fn has_set(&mut self, inventory: &Inventory, slot: i16) {
        if let Ok(slot) = usize::try_from(slot)
            && let Some(shown) = self.slots.get_mut(slot)
        {
            *shown = Some(inventory.view(slot));
        }
    }

    /// The client has changed the main hand by itself, e.g. by throwing an item
    /// away.
    pub fn has_changed_hand(&mut self, inventory: &Inventory) {
        let slot = inventory.hand_slot(false);
        self.slots[slot] = Some(inventory.view(slot));
    }

    /// The client may show anything in this hand now.
    pub fn forget_hand(&mut self, inventory: &Inventory, is_off_hand: bool) {
        self.slots[inventory.hand_slot(is_off_hand)] = None;
    }

    /// The client may show anything now.
    pub fn forget(&mut self) {
        self.needs_everything = true;
    }

    /// Sends everything that the client does not know yet.
    pub fn update(&mut self, inventory: &Inventory, mut send: impl FnMut(&Clientbound<'_>)) {
        let slots: [_; SLOTS] = std::array::from_fn(|slot| inventory.view(slot));
        let cursor = inventory.cursor.as_ref().map(Stack::view);
        let mut next_state = || {
            self.state = (self.state + 1) & MAX_STATE;
            self.state
        };
        if self.needs_everything {
            send(&Clientbound::Inventory {
                state: next_state(),
                slots: &slots,
                cursor,
            });
        } else {
            for (slot, stack) in (0..).zip(slots) {
                if self.slots[slot as usize] != Some(stack) {
                    let state = next_state();
                    send(&Clientbound::Slot { state, slot, stack });
                }
            }
            if self.cursor != Some(cursor) {
                send(&Clientbound::Cursor(cursor));
            }
        }
        self.slots = slots.map(Some);
        self.cursor = Some(cursor);
        self.needs_everything = false;
    }
}

#[cfg(test)]
mod tests;
