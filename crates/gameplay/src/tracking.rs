//! What clients know about the entities around them.

use std::sync::{Arc, LazyLock};

use uuid::Uuid;
use waterlemon_common::{Rotation, Vec3};
use waterlemon_data::registries::ENTITY_TYPE;
use waterlemon_protocol::play::{Clientbound, EntityData, GameMode, ItemStack, angle};

use crate::entities::{Entity, Kind};
use crate::player::{Player, encode};

/// Shorter ways, squared, do not count as movements.
const MIN_MOVEMENT: f64 = 7.629_394_5e-6;
/// The same for changes of the speed.
const MIN_ACCELERATION: f64 = 1.0e-7;
/// Clients get the position after so many ticks even if it is the same.
const POSITION_INTERVAL: i32 = 60;
/// And after so many movements they get the exact position.
const MAX_MOVEMENTS: u16 = 400;
/// The number of steps per block in a movement
const STEPS: f64 = 4096.0;

/// A kind of entity as clients know it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityType {
    /// ID in the registry `minecraft:entity_type`
    id: u16,
    /// From how far away it can be seen, in blocks
    pub range: f64,
    /// Ticks between two reports of its movement
    interval: i32,
    /// Clients calculate the way from the speed.
    has_motion: bool,
}

struct EntityTypes {
    player: EntityType,
    item: EntityType,
    falling_block: EntityType,
}

/// Ranges and intervals of the official server
static TYPES: LazyLock<EntityTypes> = LazyLock::new(|| {
    let entity_type = |name, range, interval| EntityType {
        id: ENTITY_TYPE.id(name).unwrap_or(0),
        range,
        interval,
        has_motion: true,
    };
    EntityTypes {
        player: EntityType {
            has_motion: false,
            ..entity_type("minecraft:player", 512.0, 2)
        },
        item: entity_type("minecraft:item", 96.0, 20),
        falling_block: entity_type("minecraft:falling_block", 160.0, 20),
    }
});

/// What clients see of an entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub uuid: Uuid,
    pub entity_type: EntityType,
    /// Depends on the type.
    pub data: i32,
    pub position: Vec3,
    pub motion: Vec3,
    pub rotation: Rotation,
    pub is_on_ground: bool,
    pub properties: Vec<EntityData>,
    /// Both hands and the armor from the feet to the head
    pub equipment: [Option<ItemStack>; 6],
    /// Nobody else can see a spectator.
    pub is_spectator: bool,
}

impl Player {
    pub fn look(&self) -> Look {
        let is_sneaking = self.is_sneaking;
        let is_spectator = self.game_mode == GameMode::Spectator;
        Look {
            uuid: self.profile.id,
            entity_type: TYPES.player,
            data: 0,
            position: self.position.position(),
            motion: Vec3::ZERO,
            rotation: self.position.rotation(),
            is_on_ground: self.position.is_on_ground(),
            properties: vec![
                EntityData::Flags {
                    is_sneaking,
                    is_sprinting: self.is_sprinting,
                    is_invisible: is_spectator,
                },
                EntityData::Pose { is_sneaking },
                EntityData::WholeSkin,
                EntityData::Health(self.health.points()),
            ],
            equipment: self.inventory.equipment(),
            is_spectator,
        }
    }
}

impl Entity {
    pub fn look(&self) -> Look {
        let (entity_type, data, property) = match &self.kind {
            Kind::Item { stack, .. } => (TYPES.item, 0, EntityData::Item(stack.view())),
            Kind::FallingBlock { state, start } => (
                TYPES.falling_block,
                state.id().into(),
                EntityData::Start(*start),
            ),
        };
        let mut motion = self.motion;
        if self.is_on_ground {
            // Gravity does not move what lies on the ground.
            motion.y = motion.y.max(0.0);
        }
        Look {
            uuid: self.uuid,
            entity_type,
            data,
            position: self.position,
            motion,
            rotation: Rotation {
                yaw: 0.0,
                pitch: 0.0,
            },
            is_on_ground: self.is_on_ground,
            properties: vec![property],
            equipment: [None; 6],
            is_spectator: false,
        }
    }
}

/// An entity and what the clients that see it have been told.
pub struct Tracked {
    known: Look,
    ticks: i32,
    /// Since the clients got the exact position
    movements: u16,
}

/// Collects packets for several clients.
#[derive(Default)]
struct Packets(Vec<Arc<[u8]>>);

impl Packets {
    fn add(&mut self, packet: &Clientbound<'_>) {
        self.0.extend(encode(packet));
    }

    fn add_equipment(&mut self, entity: i32, slots: &[(u8, Option<ItemStack>)]) {
        if !slots.is_empty() {
            self.add(&Clientbound::Equipment { entity, slots });
        }
    }
}

impl Tracked {
    pub fn new(look: Look) -> Self {
        Self {
            known: look,
            ticks: 0,
            movements: 0,
        }
    }

    /// The packets for a client that does not know the entity yet. It gets the
    /// same as the others before.
    pub fn introduce(&self, entity: i32) -> Vec<Arc<[u8]>> {
        let look = &self.known;
        let mut packets = Packets::default();
        packets.add(&Clientbound::AddEntity {
            entity,
            uuid: look.uuid,
            kind: look.entity_type.id,
            position: look.position,
            motion: look.motion,
            rotation: look.rotation,
            data: look.data,
        });
        packets.add(&Clientbound::EntityData {
            entity,
            data: &look.properties,
        });
        let equipment = (0..).zip(look.equipment);
        let equipment: Vec<_> = equipment.filter(|(_, stack)| stack.is_some()).collect();
        packets.add_equipment(entity, &equipment);
        packets.0
    }

    /// Returns the packets for those who know the entity already.
    pub fn update(&mut self, entity: i32, look: &Look, is_surprising: bool) -> Vec<Arc<[u8]>> {
        let mut packets = Packets::default();
        if self.ticks % look.entity_type.interval == 0 || is_surprising {
            self.move_to(entity, look, &mut packets);
        }
        self.ticks = self.ticks.wrapping_add(1);

        if self.known.properties != look.properties {
            let known = &self.known.properties;
            let new = look.properties.iter().copied();
            let data: Vec<_> = new.filter(|property| !known.contains(property)).collect();
            packets.add(&Clientbound::EntityData {
                entity,
                data: &data,
            });
            self.known.properties.clone_from(&look.properties);
        }
        if self.known.equipment != look.equipment {
            let known = self.known.equipment;
            let slots = (0..).zip(look.equipment);
            let slots = slots.filter(|(slot, stack)| known[usize::from(*slot)] != *stack);
            packets.add_equipment(entity, &slots.collect::<Vec<_>>());
            self.known.equipment = look.equipment;
        }
        packets.0
    }

    fn move_to(&mut self, entity: i32, look: &Look, packets: &mut Packets) {
        let known = &mut self.known;
        let turn = |rotation: Rotation| (angle(rotation.yaw), angle(rotation.pitch));
        let (old_turn, new_turn) = (turn(known.rotation), turn(look.rotation));
        let has_turned = old_turn != new_turn;
        let has_moved = (look.position - known.position).length_squared() >= MIN_MOVEMENT
            || self.ticks % POSITION_INTERVAL == 0;
        let steps = |position: Vec3| {
            [position.x, position.y, position.z].map(|value| (value * STEPS + 0.5).floor())
        };
        let (from, to) = (steps(known.position), steps(look.position));
        let way = [0, 1, 2].map(|axis| to[axis] - from[axis]);
        let is_near = way.iter().all(|way| i16::try_from(*way as i64).is_ok());

        self.movements += 1;
        let rotation = has_turned.then_some(look.rotation);
        let is_exact =
            !is_near || self.movements > MAX_MOVEMENTS || known.is_on_ground != look.is_on_ground;
        if is_exact {
            self.movements = 0;
            packets.add(&Clientbound::SyncEntity {
                entity,
                position: look.position,
                rotation: look.rotation,
                on_ground: look.is_on_ground,
            });
        } else if has_moved || has_turned {
            packets.add(&Clientbound::MoveEntity {
                entity,
                movement: has_moved.then_some(way.map(|way| way as i16)),
                rotation,
                on_ground: look.is_on_ground,
            });
        }
        if is_exact || has_moved {
            known.position = look.position;
        }
        if old_turn.0 != new_turn.0 {
            packets.add(&Clientbound::RotateHead {
                entity,
                yaw: look.rotation.yaw,
            });
        }
        known.rotation = look.rotation;
        known.is_on_ground = look.is_on_ground;

        let acceleration = (look.motion - known.motion).length_squared();
        let has_stopped = look.motion == Vec3::ZERO && acceleration > 0.0;
        if look.entity_type.has_motion && (acceleration > MIN_ACCELERATION || has_stopped) {
            packets.add(&Clientbound::EntityMotion {
                entity,
                motion: look.motion,
            });
            known.motion = look.motion;
        }
    }
}
