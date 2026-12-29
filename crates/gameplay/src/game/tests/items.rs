use waterlemon_protocol::play::{Click, ClickKind, EntityData};

use super::*;

impl World {
    fn count(&mut self, id: i32, name: &str) -> u32 {
        let slots = self.player(id).inventory.equipment();
        let item = stack(name, 1).item;
        let hands = slots.iter().take(2).flatten();
        let held = hands.filter(|stack| stack.item == item);
        held.map(|stack| u32::from(stack.count)).sum()
    }
}

fn click(slot: i16, kind: ClickKind, button: i8) -> Serverbound {
    Serverbound::Click(Click {
        container: 0,
        state: 1,
        slot,
        button,
        kind,
        changed: Vec::new(),
        cursor: None,
    })
}

#[test]
fn joining_player_learns_everything_about_himself() {
    let (mut world, _dir) = World::new();
    let client = world.join(1);
    let abilities = Clientbound::Abilities {
        game_mode: GameMode::Survival,
        is_flying: false,
    };
    let spawn = Clientbound::SpawnPosition {
        dimension: "minecraft:overworld",
        block: world.game.world.level.spawn,
    };
    let inventory = Clientbound::Inventory {
        state: 1,
        slots: &[None; 46],
        cursor: None,
    };
    for packet in [&abilities, &spawn, &inventory, &Clientbound::HeldSlot(0)] {
        assert!(client.find(packet).is_some(), "{packet:?}");
    }
}

#[test]
fn thrown_items_can_be_picked_up_after_two_seconds() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let mut other = world.enter(2);
    world.hold(1, "stone", 5);
    world.game.tick();
    client.receive();
    client.received.clear();
    client.send(Serverbound::Drop { whole_stack: false });
    world.game.tick();
    assert_eq!(world.items(), [("stone", 1)]);
    assert_eq!(world.held(1), Some(("stone", 4)));
    let (id, item) = world.game.world.entities.iter().next().expect("an item");
    let (id, position) = (*id, item.position);
    // It starts at the eyes and flies to the south.
    assert!((position.y + 58.68).abs() < 0.2 && position.z > 0.7);
    assert!((position.x - 0.5).abs() < 0.1);
    // The client has removed the item already.
    client.receive();
    let update = Clientbound::Slot {
        state: 2,
        slot: 36,
        stack: Some(stack("stone", 4).view()),
    };
    assert!(client.find(&update).is_none());

    // Nobody gets it at once, not even the one who stands there.
    let follow = |world: &World| {
        let position = world.game.world.entities[&id].position;
        client.walk_to(position.x, position.z);
    };
    for _ in 0..38 {
        follow(&world);
        world.game.tick();
        assert_eq!(world.items().len(), 1);
    }
    follow(&world);
    world.ticks(2);
    assert_eq!(world.items(), []);
    assert_eq!(world.held(1), Some(("stone", 5)));
    other.receive();
    let taken = Clientbound::TakeItem {
        item: id,
        collector: 1,
        count: 1,
    };
    let gone = Clientbound::RemoveEntities(&[id]);
    // Otherwise it could not fly to the player.
    assert!(other.find(&taken).is_some() && other.find(&taken) < other.find(&gone));
}

#[test]
fn whole_stack_can_be_thrown() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    world.hold(1, "stone", 5);
    client.send(Serverbound::Drop { whole_stack: true });
    client.send(Serverbound::Drop { whole_stack: true });
    world.game.tick();
    assert_eq!(world.items(), [("stone", 5)]);
    assert_eq!(world.held(1), None);
}

#[test]
fn full_inventory_leaves_the_rest_on_the_ground() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let inventory = &mut world.player(1).inventory;
    for slot in 9..45 {
        assert!(inventory.set(slot, Some(stack("dirt", 64))));
    }
    assert!(inventory.set(36, Some(stack("stone", 62))));
    let near = Vec3::new(1.0, -60.0, 1.0);
    let item = world.drop_item("stone", 5, near, Vec3::ZERO);
    world.drop_item("diamond", 1, near, Vec3::ZERO);
    world.game.tick();
    assert_eq!(world.held(1), Some(("stone", 64)));
    assert_eq!(world.items(), [("stone", 3), ("diamond", 1)]);
    client.receive();
    // Clients only see how whole stacks fly to a player.
    assert!(!client.has_packet(127));
    let rest = Clientbound::EntityData {
        entity: item,
        data: &[EntityData::Item(stack("stone", 3).view())],
    };
    assert!(client.find(&rest).is_some());
}

#[test]
fn creative_players_pick_up_even_if_there_is_no_room() {
    let (mut world, _dir) = World::new();
    let _client = world.enter(1);
    world.player(1).game_mode = GameMode::Creative;
    for slot in 9..45 {
        let is_set = world.player(1).inventory.set(slot, Some(stack("dirt", 64)));
        assert!(is_set);
    }
    world.drop_item("stone", 5, Vec3::new(1.0, -60.0, 1.0), Vec3::ZERO);
    world.game.tick();
    assert_eq!(world.items(), []);
}

#[test]
fn only_near_items_are_picked_up() {
    let (mut world, _dir) = World::new();
    let _client = world.enter(1);
    // The body ends at 0.8, the arms reach 1 block farther, and the item is
    // 0.25 wide.
    world.drop_item("stone", 1, Vec3::new(2.0, -60.0, 0.5), Vec3::ZERO);
    world.game.tick();
    assert_eq!(world.items(), [("stone", 1)]);
    world.drop_item("dirt", 1, Vec3::new(1.9, -60.0, 0.5), Vec3::ZERO);
    world.game.tick();
    assert_eq!(world.items(), [("stone", 1)]);

    world.player(1).game_mode = GameMode::Spectator;
    world.drop_item("dirt", 1, Vec3::new(0.5, -60.0, 0.5), Vec3::ZERO);
    world.game.tick();
    assert_eq!(world.items().len(), 2);
}

#[test]
fn hotbar_and_hands() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    world.hold(1, "stone", 5);
    client.send(Serverbound::HoldSlot(3));
    world.game.tick();
    assert_eq!(world.held(1), None);
    client.send(Serverbound::HoldSlot(9));
    client.send(Serverbound::HoldSlot(u16::MAX));
    world.game.tick();
    assert_eq!(world.player(1).inventory.selected(), 3);
    client.send(Serverbound::HoldSlot(0));
    client.send(Serverbound::SwapHands);
    world.game.tick();
    assert_eq!(world.held(1), None);
    assert_eq!(world.count(1, "stone"), 5);
}

#[test]
fn clicks_move_items_and_can_throw_them() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    world.hold(1, "stone", 5);
    // Takes the stack and puts one item into the crafting grid.
    client.send(click(36, ClickKind::Pickup, 0));
    client.send(click(1, ClickKind::Pickup, 1));
    world.game.tick();
    assert_eq!(world.held(1), None);
    // The client did not say what it shows, so it gets the real state.
    client.receive();
    let slot = Clientbound::Slot {
        state: 2,
        slot: 1,
        stack: Some(stack("stone", 1).view()),
    };
    let cursor = Clientbound::Cursor(Some(stack("stone", 4).view()));
    assert!(client.find(&slot).is_some() && client.find(&cursor).is_some());

    // One item out of the window
    client.send(click(-999, ClickKind::Pickup, 1));
    world.game.tick();
    assert_eq!(world.items(), [("stone", 1)]);
    client.send(Serverbound::CloseContainer);
    world.game.tick();
    assert_eq!(world.held(1), Some(("stone", 4)));

    // Clicks in other windows and by spectators do nothing.
    let Serverbound::Click(other) = click(36, ClickKind::Pickup, 0) else {
        panic!("not a click");
    };
    client.send(Serverbound::Click(Click {
        container: 3,
        ..other
    }));
    world.game.tick();
    assert_eq!(world.held(1), Some(("stone", 4)));
    world.player(1).game_mode = GameMode::Spectator;
    client.send(click(36, ClickKind::Pickup, 0));
    client.send(Serverbound::Drop { whole_stack: true });
    client.send(Serverbound::SwapHands);
    world.game.tick();
    assert_eq!(world.held(1), Some(("stone", 4)));
}

#[test]
fn creative_players_take_what_they_want() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let wish = |slot, name, count| {
        let stack = Some(stack(name, count).view());
        client.send(Serverbound::CreativeSlot { slot, stack });
    };
    wish(36, "diamond", 64);
    world.game.tick();
    assert_eq!(world.held(1), None);

    world.player(1).game_mode = GameMode::Creative;
    wish(36, "diamond", 64);
    // Impossible slots and stacks
    wish(0, "dirt", 1);
    wish(46, "dirt", 1);
    client.send(Serverbound::CreativeSlot {
        slot: 37,
        stack: Some(waterlemon_protocol::play::ItemStack {
            count: 65,
            ..stack("dirt", 1).view()
        }),
    });
    world.game.tick();
    assert_eq!(world.held(1), Some(("diamond", 64)));
    client.receive();
    let echo = Clientbound::Slot {
        state: 2,
        slot: 36,
        stack: Some(stack("diamond", 64).view()),
    };
    assert!(client.find(&echo).is_none());
    client.send(Serverbound::HoldSlot(1));
    client.send(Serverbound::CreativeSlot {
        slot: 36,
        stack: None,
    });
    world.game.tick();
    assert_eq!(world.held(1), None);
    client.send(Serverbound::HoldSlot(0));
    world.game.tick();
    assert_eq!(world.held(1), None);
}

#[test]
fn creative_players_cannot_flood_the_world_with_items() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    world.player(1).game_mode = GameMode::Creative;
    for _ in 0..100 {
        client.send(Serverbound::CreativeSlot {
            slot: -1,
            stack: Some(stack("egg", 16).view()),
        });
    }
    world.game.tick();
    assert_eq!(world.items().len(), 74);
}
