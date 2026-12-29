//! The saved form of players and entities, which is the same as in vanilla.
//!
//! Everything that this server does not use stays as it is, so that nothing
//! gets lost when somebody opens a vanilla world.

use uuid::Uuid;
use waterlemon_common::{BlockPos, Rotation, TARGET_VERSION, Vec3};
use waterlemon_nbt::{Compound, Tag};
use waterlemon_protocol::play::GameMode;
use waterlemon_world::BlockState;

use crate::DIMENSION;
use crate::entities::{Entity, Kind};
use crate::health::Health;
use crate::inventory::Inventory;
use crate::item::Stack;
use crate::movement::PlayerPosition;
use crate::player::Player;

const ITEM: &str = "minecraft:item";
const FALLING_BLOCK: &str = "minecraft:falling_block";
/// Entities with these values behave differently. Such ones are left alone.
const UNSUPPORTED: [&str; 3] = ["Passengers", "NoGravity", "TileEntityData"];
/// Faster entities stand still in vanilla.
const MAX_SPEED: f64 = 10.0;

fn numbers<const N: usize>(values: [f64; N]) -> Tag {
    Tag::List(values.map(Tag::Double).into())
}

fn vector(saved: Option<&Tag>) -> Option<Vec3> {
    let Some(Tag::List(values)) = saved else {
        return None;
    };
    let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = values[..] else {
        return None;
    };
    let is_valid = [x, y, z].iter().all(|value| value.is_finite());
    is_valid.then_some(Vec3 { x, y, z })
}

fn uuid(saved: Option<&Tag>) -> Option<Uuid> {
    let Some(Tag::IntArray(numbers)) = saved else {
        return None;
    };
    let numbers = <[i32; 4]>::try_from(&numbers[..]).ok()?;
    let id = numbers.iter().fold(0, |id, number| {
        id << 32 | u128::from(number.cast_unsigned())
    });
    Some(Uuid::from_u128(id))
}

fn uuid_to_nbt(id: Uuid) -> Tag {
    let part = |shift: u32| ((id.as_u128() >> shift) as u32).cast_signed();
    Tag::IntArray([96, 64, 32, 0].map(part).into())
}

fn is_true(saved: Option<&Tag>) -> bool {
    matches!(saved, Some(Tag::Byte(value)) if *value != 0)
}

fn text(text: &str) -> Tag {
    Tag::String(text.into())
}

impl Entity {
    /// Reads a saved entity. Returns `None` if this server cannot handle it.
    pub fn from_nbt(saved: &Compound) -> Option<Self> {
        let Some(Tag::String(id)) = saved.get("id") else {
            return None;
        };
        if UNSUPPORTED.iter().any(|name| saved.contains_key(*name)) {
            return None;
        }
        let position = vector(saved.get("Pos"))?;
        let mut other = saved.clone();
        let (age, kind) = match &id[..] {
            ITEM => {
                let Some(Tag::Compound(stack)) = saved.get("Item") else {
                    return None;
                };
                let stack = Stack::from_nbt(stack)?;
                let mut short = |name| match other.remove(name) {
                    Some(Tag::Short(value)) => value,
                    _ => 0,
                };
                let (pickup_delay, age) = (short("PickupDelay"), short("Age"));
                let kind = Kind::Item {
                    stack,
                    pickup_delay,
                    owner: uuid(other.remove("Owner").as_ref()),
                };
                (age.into(), kind)
            }
            FALLING_BLOCK => {
                let state = BlockState::from_nbt(saved.get("BlockState")?)?;
                let start = BlockPos::from(position);
                let time = match other.remove("Time") {
                    Some(Tag::Int(time)) => time,
                    _ => 0,
                };
                (time, Kind::FallingBlock { state, start })
            }
            _ => return None,
        };
        let motion = vector(saved.get("Motion")).unwrap_or(Vec3::ZERO);
        let limited = |speed: f64| if speed.abs() > MAX_SPEED { 0.0 } else { speed };
        for name in [
            "id",
            "Pos",
            "Motion",
            "OnGround",
            "UUID",
            "Item",
            "BlockState",
        ] {
            other.remove(name);
        }
        Some(Self {
            uuid: uuid(saved.get("UUID")).unwrap_or_default(),
            position,
            motion: Vec3::new(limited(motion.x), limited(motion.y), limited(motion.z)),
            is_on_ground: is_true(saved.get("OnGround")),
            age,
            is_surprising: false,
            kind,
            other,
        })
    }

    pub fn to_nbt(&self) -> Compound {
        let Self {
            position, motion, ..
        } = self;
        let mut saved = self.other.clone();
        saved.extend([
            ("Pos".into(), numbers([position.x, position.y, position.z])),
            ("Motion".into(), numbers([motion.x, motion.y, motion.z])),
            ("OnGround".into(), Tag::Byte(self.is_on_ground.into())),
            ("UUID".into(), uuid_to_nbt(self.uuid)),
        ]);
        match &self.kind {
            Kind::Item {
                stack,
                pickup_delay,
                owner,
            } => {
                saved.extend([
                    ("id".into(), text(ITEM)),
                    ("Age".into(), Tag::Short(self.age as i16)),
                    ("PickupDelay".into(), Tag::Short(*pickup_delay)),
                    ("Item".into(), Tag::Compound(stack.to_nbt())),
                ]);
                saved.extend(owner.map(|owner| ("Owner".into(), uuid_to_nbt(owner))));
            }
            Kind::FallingBlock { state, .. } => saved.extend([
                ("id".into(), text(FALLING_BLOCK)),
                ("Time".into(), Tag::Int(self.age)),
                ("BlockState".into(), state.to_nbt()),
            ]),
        }
        saved
    }
}

/// What is known about a player from the last time. Everything has a value for
/// new players.
#[derive(Default)]
pub struct SavedPlayer {
    /// `None` if the player has to start at the spawn point.
    pub place: Option<PlayerPosition>,
    /// `None` for that of new players
    pub game_mode: Option<GameMode>,
    pub is_flying: bool,
    pub health: Health,
    pub inventory: Inventory,
    /// Everything that the server does not use
    pub other: Compound,
}

impl SavedPlayer {
    pub fn from_nbt(mut saved: Compound) -> Self {
        let game_mode = match saved.get("playerGameType") {
            Some(Tag::Int(id)) => GameMode::from_id(*id),
            _ => None,
        };
        let is_flying = match saved.get("abilities") {
            Some(Tag::Compound(abilities)) => is_true(abilities.get("flying")),
            _ => false,
        };
        let health = match saved.get("Health") {
            Some(Tag::Float(points)) => Health::with_points(*points),
            _ => Health::default(),
        };
        Self {
            place: place(&saved),
            game_mode,
            is_flying: is_flying && game_mode == Some(GameMode::Creative),
            health,
            inventory: Inventory::take_from(&mut saved),
            other: saved,
        }
    }
}

/// Where a player was. The other dimensions do not exist yet.
fn place(saved: &Compound) -> Option<PlayerPosition> {
    if saved.get("Dimension") != Some(&text(DIMENSION.name)) {
        return None;
    }
    let position = vector(saved.get("Pos"))?;
    let Some(Tag::List(rotation)) = saved.get("Rotation") else {
        return None;
    };
    let [Tag::Float(yaw), Tag::Float(pitch)] = rotation[..] else {
        return None;
    };
    let mut place = PlayerPosition::saved(position, Rotation { yaw, pitch })?;
    if let Some(Tag::Double(fallen)) = saved.get("fall_distance") {
        place.resume_fall(*fallen);
    }
    Some(place)
}

impl Player {
    pub fn to_nbt(&self) -> Compound {
        let position = self.position.position();
        let Rotation { yaw, pitch } = self.position.rotation();
        let mut saved = self.other.clone();
        self.inventory.save(&mut saved);
        let abilities = saved.entry("abilities".into());
        let abilities = abilities.or_insert_with(|| Tag::Compound(Compound::new()));
        if let Tag::Compound(abilities) = abilities {
            abilities.insert("flying".into(), Tag::Byte(self.is_flying.into()));
        }
        let rotation = [yaw, pitch].map(Tag::Float).into();
        saved.extend([
            ("DataVersion".into(), Tag::Int(TARGET_VERSION.data_version)),
            ("UUID".into(), uuid_to_nbt(self.profile.id)),
            ("Dimension".into(), text(DIMENSION.name)),
            ("Pos".into(), numbers([position.x, position.y, position.z])),
            ("Rotation".into(), Tag::List(rotation)),
            // Only the client knows it.
            ("Motion".into(), numbers([0.0; 3])),
            (
                "OnGround".into(),
                Tag::Byte(self.position.is_on_ground().into()),
            ),
            ("fall_distance".into(), Tag::Double(self.position.fallen())),
            ("Health".into(), Tag::Float(self.health.points())),
            ("playerGameType".into(), Tag::Int(self.game_mode as i32)),
        ]);
        saved
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::testing::{stack, state};
    use waterlemon_common::Random;

    fn compound<const N: usize>(values: [(&str, Tag); N]) -> Compound {
        values.map(|(name, value)| (name.into(), value)).into()
    }

    /// An entity with the values that all of them have in vanilla.
    fn entity<const N: usize>(id: &str, values: [(&str, Tag); N]) -> Compound {
        let mut saved = compound([
            ("id", text(id)),
            ("Pos", numbers([1.5, -60.0, 2.5])),
            ("Motion", numbers([0.1, 0.0, -0.2])),
            ("Rotation", Tag::List([90.0, 0.0].map(Tag::Float).into())),
            ("fall_distance", Tag::Double(0.0)),
            ("Fire", Tag::Short(0)),
            ("Air", Tag::Short(300)),
            ("OnGround", Tag::Byte(1)),
            ("Invulnerable", Tag::Byte(0)),
            ("PortalCooldown", Tag::Int(0)),
            ("UUID", Tag::IntArray(vec![1, -2, 3, 4])),
        ]);
        saved.extend(compound(values));
        saved
    }

    #[test]
    fn items_and_falling_blocks_are_saved_like_in_vanilla() {
        let item = entity(
            "minecraft:item",
            [
                ("Health", Tag::Short(5)),
                ("Age", Tag::Short(77)),
                ("PickupDelay", Tag::Short(8)),
                ("Owner", uuid_to_nbt(Uuid::from_u128(5))),
                ("Item", Tag::Compound(stack("stone", 3).to_nbt())),
            ],
        );
        let stairs = state("oak_stairs[facing=east]");
        let block = entity(
            "minecraft:falling_block",
            [
                ("BlockState", stairs.to_nbt()),
                ("Time", Tag::Int(12)),
                ("DropItem", Tag::Byte(1)),
                ("HurtEntities", Tag::Byte(0)),
                ("FallHurtAmount", Tag::Float(0.0)),
                ("FallHurtMax", Tag::Int(40)),
                ("CancelDrop", Tag::Byte(0)),
            ],
        );
        let item_kind = Kind::Item {
            stack: stack("stone", 3),
            pickup_delay: 8,
            owner: Some(Uuid::from_u128(5)),
        };
        let block_kind = Kind::FallingBlock {
            state: stairs,
            start: BlockPos::new(1, -60, 2),
        };
        for (saved, age, kind) in [(item, 77, item_kind), (block, 12, block_kind)] {
            let entity = Entity::from_nbt(&saved).expect("a known entity");
            assert_eq!(entity.position, Vec3::new(1.5, -60.0, 2.5));
            assert_eq!(entity.motion, Vec3::new(0.1, 0.0, -0.2));
            assert_eq!(
                entity.uuid.as_u128(),
                0x0000_0001_FFFF_FFFE_0000_0003_0000_0004
            );
            assert!(entity.is_on_ground);
            assert_eq!((entity.age, &entity.kind), (age, &kind));
            assert_eq!(entity.to_nbt(), saved);
        }

        // A new one has only what is needed.
        let position = Vec3::new(1.0, 2.0, 3.0);
        let new = Entity::item(stack("dirt", 1), position, Vec3::ZERO, &mut Random::new(1));
        let saved = new.to_nbt();
        assert_eq!(saved["Item"], Tag::Compound(stack("dirt", 1).to_nbt()));
        assert!(!saved.contains_key("Owner"));
        assert_eq!(Entity::from_nbt(&saved), Some(new));
    }

    #[test]
    fn senseless_and_special_entities_are_left_alone() {
        let item = ("Item", Tag::Compound(stack("stone", 3).to_nbt()));
        fn known<const N: usize>(values: [(&str, Tag); N]) -> Compound {
            entity("minecraft:item", values)
        }
        assert!(Entity::from_nbt(&known([item.clone()])).is_some());
        for values in [
            ("Item", Tag::Compound(compound([("id", text("mod:wand"))]))),
            ("Item", Tag::Int(1)),
            ("Pos", numbers([0.0, f64::NAN, 0.0])),
            ("Pos", numbers([0.0, 1.0])),
            ("Pos", Tag::Int(1)),
            ("Passengers", Tag::List(Vec::new())),
            ("NoGravity", Tag::Byte(1)),
            ("id", text("minecraft:cow")),
            ("id", Tag::Int(1)),
        ] {
            let saved = known([item.clone(), values]);
            assert_eq!(Entity::from_nbt(&saved), None, "{saved:?}");
        }
        for block in [text("mod:machine"), Tag::Int(1)] {
            let saved = entity("minecraft:falling_block", [("BlockState", block)]);
            assert_eq!(Entity::from_nbt(&saved), None);
        }

        let fast = known([item, ("Motion", numbers([10.5, 9.0, -11.0]))]);
        let fast = Entity::from_nbt(&fast).expect("a known entity");
        assert_eq!(fast.motion, Vec3::new(0.0, 9.0, 0.0));
    }

    #[test]
    fn players_have_a_value_for_everything() {
        let new = SavedPlayer::from_nbt(Compound::new());
        assert!(new.place.is_none() && new.game_mode.is_none() && !new.is_flying);
        assert_eq!(new.health.points(), 20.0);

        let abilities = |flying| Tag::Compound(compound([("flying", Tag::Byte(flying))]));
        for (mode, flying, expected) in [(1, 1, true), (1, 0, false), (0, 1, false), (3, 1, false)]
        {
            let saved = compound([
                ("playerGameType", Tag::Int(mode)),
                ("abilities", abilities(flying)),
            ]);
            let player = SavedPlayer::from_nbt(saved);
            assert_eq!(player.game_mode, GameMode::from_id(mode));
            assert_eq!(player.is_flying, expected);
        }
        let saved = compound([("playerGameType", Tag::Int(9))]);
        assert_eq!(SavedPlayer::from_nbt(saved).game_mode, None);
        for (points, expected) in [(7.5, 7.5), (-3.0, 0.0), (900.0, 20.0), (f32::NAN, 20.0)] {
            let saved = compound([("Health", Tag::Float(points))]);
            assert_eq!(SavedPlayer::from_nbt(saved).health.points(), expected);
        }
    }
}
