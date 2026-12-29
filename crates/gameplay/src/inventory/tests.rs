#![allow(clippy::expect_used)]

use super::*;
use crate::testing::stack;

fn click(slot: i16, button: i8, kind: ClickKind) -> Click {
    Click {
        container: 0,
        state: 0,
        slot,
        button,
        kind,
        changed: Vec::new(),
        cursor: None,
    }
}

/// Reads for example `iron_sword*1/3`: the item, the count and the damage.
fn read(text: &str) -> Option<Stack> {
    let (name, count) = text.split_once('*')?;
    let (count, damage) = count.split_once('/').unwrap_or((count, "0"));
    let mut stack = stack(name, count.parse().expect("a count"));
    stack.damage = damage.parse().expect("the damage");
    Some(stack)
}

/// `tests/data/clicks.txt` has random clicks and what the inventory of the
/// official 26.3 classes contains afterwards.
#[test]
fn clicks_do_the_same_as_in_vanilla() {
    let mut inventory = Inventory::default();
    let mut expected = Inventory::default();
    let mut is_creative = false;
    for (line, text) in include_str!("../../tests/data/clicks.txt")
        .lines()
        .enumerate()
    {
        let mut words = text.split(' ').peekable();
        let kind = words.next();
        let mut number = || -> i16 { words.next().and_then(|w| w.parse().ok()).expect("a number") };
        let mut dropped = Vec::new();
        if kind == Some("click") {
            let (slot, button, kind) = (number(), number(), number());
            let kind = [
                ClickKind::Pickup,
                ClickKind::QuickMove,
                ClickKind::Swap,
                ClickKind::Clone,
                ClickKind::Throw,
                ClickKind::Drag,
                ClickKind::PickupAll,
            ][kind as usize];
            dropped = inventory.click(&click(slot, button as i8, kind), is_creative);
        } else {
            is_creative = words.next() == Some("creative");
            let selected = words.next().expect("the selected slot");
            expected = Inventory::default();
            expected.select(selected.parse().expect("a slot"));
        }
        let mut expected_drops = Vec::new();
        for change in words {
            let (place, stack) = change.split_once('=').expect("a change");
            match place {
                "drop" => expected_drops.extend(read(stack)),
                "cursor" => expected.cursor = read(stack),
                slot => expected.slots[slot.parse::<usize>().expect("a slot")] = read(stack),
            }
        }
        if kind == Some("start") {
            inventory = Inventory {
                slots: expected.slots.clone(),
                selected: expected.selected,
                ..Inventory::default()
            };
        }
        let line = line + 1;
        assert_eq!(dropped, expected_drops, "line {line}: {text}");
        assert_eq!(inventory.cursor, expected.cursor, "line {line}: {text}");
        assert_eq!(inventory.slots, expected.slots, "line {line}: {text}");
    }
}

#[test]
fn senseless_clicks_change_nothing() {
    let mut inventory = Inventory::default();
    inventory.add(stack("stone", 64));
    let before = inventory.slots.clone();
    for (slot, button, kind) in [
        (46, 0, ClickKind::Pickup),
        (-1, 0, ClickKind::Pickup),
        (i16::MAX, 0, ClickKind::QuickMove),
        (36, 2, ClickKind::Pickup),
        (36, 9, ClickKind::Swap),
        (-999, 0, ClickKind::Swap),
        (36, 2, ClickKind::Clone),
        (i16::MIN, 1, ClickKind::Drag),
        (36, -1, ClickKind::Drag),
        (-999, 1, ClickKind::PickupAll),
        (46, 1, ClickKind::Throw),
    ] {
        let dropped = inventory.click(&click(slot, button, kind), false);
        assert!(dropped.is_empty());
        assert!(inventory.slots == before && inventory.cursor.is_none());
    }
}

#[test]
fn stacks_go_to_equal_ones_and_then_to_the_hotbar() {
    let mut inventory = Inventory::default();
    assert!(inventory.select(3));
    assert!(!inventory.select(9));
    assert_eq!(inventory.selected(), 3);
    inventory.set(20, Some(stack("dirt", 60)));
    inventory.set(45, Some(stack("dirt", 63)));

    assert_eq!(inventory.add(stack("dirt", 10)), None);
    assert_eq!(inventory.hand(true), Some(&stack("dirt", 64)));
    assert_eq!(inventory.slots[20], Some(stack("dirt", 64)));
    assert_eq!(inventory.slots[36], Some(stack("dirt", 5)));
    // Worn out tools never stack.
    let mut sword = stack("iron_sword", 1);
    sword.damage = 3;
    assert_eq!(inventory.add(sword.clone()), None);
    assert_eq!(inventory.add(sword.clone()), None);
    assert_eq!(inventory.slots[37], Some(sword.clone()));
    assert_eq!(inventory.slots[38], Some(sword));

    for _ in 0..32 {
        assert_eq!(inventory.add(stack("iron_sword", 1)), None);
    }
    let rest = inventory.add(stack("dirt", 64));
    assert_eq!(rest, Some(stack("dirt", 5)));
    let rest = inventory.add(stack("stone", 1));
    assert_eq!(rest, Some(stack("stone", 1)));
    assert_eq!(inventory.take_all().len(), 37);
    assert!(inventory.slots.iter().all(Option::is_none));
}

#[test]
fn closing_brings_items_back() {
    let mut inventory = Inventory::default();
    inventory.set(1, Some(stack("dirt", 3)));
    inventory.set(4, Some(stack("dirt", 4)));
    inventory.cursor = Some(stack("dirt", 5));
    assert!(inventory.close().is_empty());
    assert_eq!(inventory.slots[36], Some(stack("dirt", 12)));
    assert!(inventory.cursor.is_none());

    for slot in 9..45 {
        inventory.set(slot, Some(stack("iron_sword", 1)));
    }
    inventory.set(1, Some(stack("dirt", 3)));
    assert_eq!(inventory.close(), [stack("dirt", 3)]);
}

#[test]
fn both_hands_and_the_armor_are_visible() {
    let mut inventory = Inventory::default();
    inventory.select(8);
    *inventory.hand_mut(false) = Some(stack("stone", 1));
    *inventory.hand_mut(true) = Some(stack("shield", 1));
    inventory.set(5, Some(stack("iron_helmet", 1)));
    inventory.set(8, Some(stack("iron_boots", 1)));
    let view = |name| Some(stack(name, 1).view());
    let [boots, helmet] = [view("iron_boots"), view("iron_helmet")];
    let expected = [view("stone"), view("shield"), boots, None, None, helmet];
    assert_eq!(inventory.equipment(), expected);
    inventory.swap_hands();
    assert_eq!(inventory.equipment()[..2], [view("shield"), view("stone")]);
    assert_eq!(inventory.armor().iter().flatten().count(), 2);
}

#[test]
fn inventories_are_saved_like_in_vanilla() {
    let mut inventory = Inventory::default();
    inventory.select(2);
    let places = [
        (5, "iron_helmet"),
        (9, "dirt"),
        (35, "sand"),
        (36, "stone"),
        (44, "bow"),
        (45, "shield"),
    ];
    for (slot, name) in places {
        inventory.set(slot, Some(stack(name, 1)));
    }
    let mut saved = Compound::new();
    inventory.save(&mut saved);

    let Some(Tag::List(stacks)) = saved.get("Inventory") else {
        panic!("no inventory");
    };
    let slots: Vec<_> = stacks
        .iter()
        .map(|stack| match stack {
            Tag::Compound(stack) => stack["Slot"].clone(),
            _ => panic!("not a stack"),
        })
        .collect();
    assert_eq!(slots, [9, 35, 0, 8].map(Tag::Byte));
    let Some(Tag::Compound(equipment)) = saved.get("equipment") else {
        panic!("no equipment");
    };
    assert_eq!(Vec::from_iter(equipment.keys()), ["head", "offhand"]);
    assert_eq!(saved["SelectedItemSlot"], Tag::Int(2));

    let read = Inventory::take_from(&mut saved);
    assert_eq!(read.slots, inventory.slots);
    assert_eq!(read.selected, 2);
    assert!(saved.is_empty(), "{saved:?}");

    // Slots that do not exist and other nonsense stay where they are.
    let wrong = |slot| {
        let mut stack = stack("stone", 1).to_nbt();
        stack.insert("Slot".into(), slot);
        Tag::Compound(stack)
    };
    let list = [Tag::Byte(36), Tag::Byte(-1), Tag::Int(0)].map(wrong);
    let mut saved = Compound::from([
        (
            "Inventory".into(),
            Tag::List([&list[..], &[Tag::Int(1)]].concat()),
        ),
        ("equipment".into(), Tag::Int(1)),
        ("SelectedItemSlot".into(), Tag::Int(-5)),
    ]);
    let before = saved.clone();
    let read = Inventory::take_from(&mut saved);
    assert!(read.slots.iter().all(Option::is_none));
    assert_eq!(read.selected, 0);
    assert_eq!(saved["Inventory"], before["Inventory"]);
    assert_eq!(saved["equipment"], before["equipment"]);
}

/// The packets with the names of their kinds.
fn updates(shown: &mut ShownInventory, inventory: &Inventory) -> Vec<String> {
    let mut packets = Vec::new();
    shown.update(inventory, |packet| {
        packets.push(match packet {
            Clientbound::Inventory { state, slots, .. } => {
                format!("{state}: {} slots", slots.len())
            }
            Clientbound::Slot { state, slot, stack } => {
                format!(
                    "{state}: {slot} has {}",
                    stack.map_or(0, |stack| stack.count)
                )
            }
            Clientbound::Cursor(stack) => {
                format!("cursor has {}", stack.map_or(0, |stack| stack.count))
            }
            other => panic!("unexpected {other:?}"),
        });
    });
    packets
}

#[test]
fn clients_get_only_what_they_do_not_know() {
    let mut inventory = Inventory::default();
    let mut shown = ShownInventory::default();
    inventory.set(36, Some(stack("stone", 5)));
    assert_eq!(updates(&mut shown, &inventory), ["1: 46 slots"]);
    assert!(updates(&mut shown, &inventory).is_empty());
    inventory.add(stack("stone", 1));
    assert_eq!(updates(&mut shown, &inventory), ["2: 36 has 6"]);

    // The client knows the result of its own click.
    let stone = |count| {
        let item = stack("stone", 1).item;
        Some(ExpectedStack {
            item,
            count,
            components: 0,
        })
    };
    let mut half = click(36, 1, ClickKind::Pickup);
    half.state = 2;
    half.changed = vec![(36, stone(3))];
    half.cursor = stone(3);
    inventory.click(&half, false);
    shown.clicked(&inventory, &half);
    assert!(updates(&mut shown, &inventory).is_empty());

    // It thinks that it has put down two of three stones and changed a slot
    // that does not exist.
    let mut one = click(36, 1, ClickKind::Pickup);
    one.state = 2;
    one.changed = vec![(36, stone(5)), (99, None), (-3, None)];
    one.cursor = stone(1);
    inventory.click(&one, false);
    shown.clicked(&inventory, &one);
    assert_eq!(
        updates(&mut shown, &inventory),
        ["3: 36 has 4", "cursor has 2"]
    );

    // A click that is older than the last change.
    let mut late = click(36, 0, ClickKind::Pickup);
    late.state = 2;
    late.changed = vec![(36, stone(6))];
    inventory.click(&late, false);
    shown.clicked(&inventory, &late);
    assert_eq!(updates(&mut shown, &inventory), ["4: 46 slots"]);

    inventory.set(9, Some(stack("dirt", 1)));
    shown.has_set(&inventory, 9);
    shown.has_set(&inventory, -1);
    assert!(updates(&mut shown, &inventory).is_empty());
    shown.forget();
    shown.state = MAX_STATE;
    assert_eq!(updates(&mut shown, &inventory), ["0: 46 slots"]);
}
