//! What hurts players, and their death.

use std::f64::consts::TAU;

use waterlemon_common::{Rotation, Vec3};
use waterlemon_data::registries::SOUND_EVENT;
use waterlemon_data::synchronized::DAMAGE_TYPE;
use waterlemon_protocol::play::{Clientbound, EntityData, GameMode, SoundSource};
use waterlemon_protocol::text::Text;
use waterlemon_world::BlockState;

use super::Game;
use crate::entities::Kind;
use crate::health::{Health, Hit, after_armor, fall_damage};
use crate::{DIMENSION, physics};

pub const INVALID_TARGET: &str = "multiplayer.disconnect.invalid_entity_attacked";
/// How much farther than usual a victim can be. It may have moved on the
/// attacker's screen already.
const REACH_TOLERANCE: f64 = 3.0;
/// The speed that every hit gives to the victim
const PUSH: f64 = 0.4;
/// What a hit adds in a sprint
const SPRINT_PUSH: f64 = 0.5;
/// Falls over a longer way have their own message.
const DEEP_FALL: f64 = 5.0;
/// More damage by a fall than this has another sound.
const BIG_FALL_DAMAGE: f32 = 4.0;
/// The first slot of the armor in `minecraft:set_equipment`
const ARMOR: std::ops::Range<u8> = 2..6;

/// Why a player loses health.
#[derive(Debug, Clone, Copy)]
pub enum Cause {
    /// A fall over this height
    Fall(f64),
    /// The emptiness below the world
    Void,
    /// The entity of another player
    Attack(i32),
    /// The command `/kill`
    Kill,
}

impl Cause {
    /// The name in the registry `minecraft:damage_type`
    fn name(self) -> &'static str {
        match self {
            Self::Fall(_) => "minecraft:fall",
            Self::Void => "minecraft:out_of_world",
            Self::Attack(_) => "minecraft:player_attack",
            Self::Kill => "minecraft:generic_kill",
        }
    }
}

/// The parts of the height and of the damage that remain when somebody falls on
/// a block.
fn softness(state: BlockState) -> (f64, f64) {
    let block = state.block_id();
    let is = |name| block == BlockState::named(name).block_id();
    let beds = waterlemon_data::tag("minecraft:block", "minecraft:beds");
    if beds.contains(&block) || is("minecraft:shelf_mushroom") {
        (0.5, 1.0)
    } else if is("minecraft:hay_block") || is("minecraft:honey_block") {
        (1.0, 0.2)
    } else if is("minecraft:slime_block") {
        (1.0, 0.0)
    } else {
        (1.0, 1.0)
    }
}

/// The speed of a player after a push. `direction` has the length 1.
fn pushed(motion: Vec3, direction: Vec3, power: f64, is_on_ground: bool) -> Vec3 {
    let y = if is_on_ground {
        (motion.y / 2.0 + power).min(0.4)
    } else {
        motion.y
    };
    Vec3::new(
        motion.x / 2.0 + direction.x * power,
        y,
        motion.z / 2.0 + direction.z * power,
    )
}

impl Game {
    /// Plays a sound of a player.
    fn player_sound(&mut self, id: i32, name: &str, pitch: f32, except: Option<i32>) {
        let name = format!("minecraft:entity.player.{name}");
        self.sound_at(id, &name, 1.0, pitch, except);
    }

    /// Plays a sound where a player is.
    pub(super) fn sound_at(
        &mut self,
        id: i32,
        name: &str,
        volume: f32,
        pitch: f32,
        except: Option<i32>,
    ) {
        if let (Some(sound), Some(player)) = (SOUND_EVENT.id(name), self.players.get(&id)) {
            let packet = Clientbound::Sound {
                sound,
                source: SoundSource::Players,
                position: player.position.position(),
                volume,
                pitch,
            };
            self.world.show(player.position.chunk(), except, &packet);
        }
    }

    /// The voices of players are not always the same.
    fn voice(&mut self, id: i32, name: &str) {
        let random = &mut self.world.random;
        let pitch = 1.0 + (random.fraction() - random.fraction()) * 0.2;
        // The own client plays the sound by itself.
        self.player_sound(id, name, pitch as f32, Some(id));
    }

    /// Lets a player land after a fall over this height.
    pub(super) fn land(&mut self, id: i32, height: f64) {
        let Some(player) = self.players.get(&id) else {
            return;
        };
        let feet = player.position.position();
        let mut below = player.body();
        below.max[1] = below.min[1];
        below.min[1] -= 0.01;
        let ground = physics::obstacles(&self.world.chunks.map, &below)
            .filter(|(_, part)| physics::overlap(part, &below))
            .min_by(|(_, a), (_, b)| {
                let distance = |part| physics::distance_squared(part, feet);
                distance(a).total_cmp(&distance(b))
            });
        let (kept_height, kept_damage) = ground.map_or((1.0, 1.0), |(state, _)| softness(state));
        let damage = fall_damage(height * kept_height, kept_damage);
        if damage > 0.0 {
            let is_big = damage > BIG_FALL_DAMAGE;
            let sound = if is_big { "big_fall" } else { "small_fall" };
            self.player_sound(id, sound, 1.0, Some(id));
            self.hurt(id, Cause::Fall(height), damage);
        }
    }

    /// Hurts a player. Returns `None` if the player does not feel it.
    pub(super) fn hurt(&mut self, id: i32, cause: Cause, damage: f32) -> Option<Hit> {
        let player = self.players.get_mut(&id)?;
        let is_immortal = matches!(player.game_mode, GameMode::Creative | GameMode::Spectator);
        let is_protected = match cause {
            Cause::Kill => player.health.is_dead(),
            Cause::Void => !player.is_active(),
            Cause::Fall(_) | Cause::Attack(_) => !player.is_active() || is_immortal,
        };
        if is_protected {
            return None;
        }
        let hit = player.health.hit(damage)?;
        let attacker = match cause {
            Cause::Attack(attacker) => Some(attacker),
            Cause::Fall(_) | Cause::Void | Cause::Kill => None,
        };
        // Armor only helps against other players.
        let lost = if attacker.is_some() {
            let worn = player.inventory.armor().iter().flatten();
            let (armor, toughness) = worn.fold((0.0, 0.0), |(armor, toughness), piece| {
                let facts = piece.facts();
                (armor + facts.armor, toughness + facts.toughness)
            });
            after_armor(hit.damage, armor, toughness)
        } else {
            hit.damage
        };
        player.health.lose(lost);
        let is_dead = player.health.is_dead();
        let chunk = player.position.chunk();
        if attacker.is_some() {
            let wear = (hit.damage / 4.0).max(1.0) as u16;
            for slot in ARMOR {
                self.wear(id, slot, wear);
            }
        }
        if hit.is_new {
            if let Some(kind) = DAMAGE_TYPE.id(cause.name()) {
                let packet = Clientbound::Damage {
                    entity: id,
                    kind,
                    attacker,
                };
                self.world.show(chunk, None, &packet);
            }
            self.voice(id, if is_dead { "death" } else { "hurt" });
        }
        if is_dead {
            self.die(id, cause);
        }
        Some(hit)
    }

    fn die(&mut self, id: i32, cause: Cause) {
        self.stop_digging(id);
        let name = |id| {
            let player = self.players.get(&id);
            Text::literal(player.map_or("", |player| &player.profile.name))
        };
        let message = match cause {
            Cause::Fall(height) if height > DEEP_FALL => {
                Text::translate("death.fell.accident.generic", [name(id)])
            }
            Cause::Fall(_) => Text::translate("death.attack.fall", [name(id)]),
            Cause::Void => Text::translate("death.attack.outOfWorld", [name(id)]),
            Cause::Attack(by) => Text::translate("death.attack.player", [name(id), name(by)]),
            Cause::Kill => Text::translate("death.attack.genericKill", [name(id)]),
        };
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        player.send(&Clientbound::Died {
            player: id,
            message: &message,
        });
        let chunk = player.position.chunk();
        let stacks = if player.game_mode == GameMode::Spectator {
            Vec::new()
        } else {
            player.inventory.take_all()
        };
        for stack in stacks {
            let random = &mut self.world.random;
            let (turn, speed) = (random.fraction() * TAU, random.fraction() * 0.5);
            let motion = Vec3::new(turn.cos() * speed, 0.2, turn.sin() * speed);
            self.drop_from(id, stack, motion);
        }
        self.world
            .show(chunk, None, &Clientbound::Death { entity: id });
        self.announce(&message);
    }

    /// Remembers that a dead player wants a new life.
    pub(super) fn ask_for_respawn(&mut self, id: i32) {
        if let Some(player) = self.players.get_mut(&id)
            && player.health.is_dead()
            && !player.is_respawning
        {
            player.is_respawning = true;
        }
    }

    /// Gives a dead player a new life at the spawn point.
    pub(super) fn respawn(&mut self, id: i32) {
        let Some(player) = self.players.get(&id) else {
            return;
        };
        let game_mode = player.game_mode;
        // The others must not see the dead body move.
        self.tracked.remove(&id);
        for other in self.players.values_mut() {
            if other.seen.remove(&id) {
                other.send(&Clientbound::RemoveEntities(&[id]));
            }
        }
        let login = self.login(id, game_mode);
        let place = self.start_position();
        let spawn = self.world.level.spawn;
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        player.is_respawning = false;
        player.health = Health::default();
        player.is_sneaking = false;
        player.is_sprinting = false;
        player.is_flying = false;
        player.shown.forget();
        player.wait_for_client();
        player.send(&Clientbound::Respawn(&login));
        self.teleport(id, place, Rotation::default());
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        player.send(&Clientbound::SpawnPosition {
            dimension: DIMENSION.name,
            block: spawn,
        });
        player.send(&Clientbound::Abilities {
            game_mode,
            is_flying: false,
        });
        player.send(&Clientbound::ChunksLoadStart);
        player.send(&Clientbound::EntityData {
            entity: id,
            data: &[EntityData::WholeSkin],
        });
        self.show_commands(id);
    }

    /// Lets a player hit an entity with the item in the main hand.
    pub(super) fn attack(&mut self, id: i32, target: i32) {
        let Some(attacker) = self.players.get_mut(&id) else {
            return;
        };
        if attacker.game_mode == GameMode::Spectator {
            return;
        }
        let creative_reach = if attacker.game_mode == GameMode::Creative {
            2.0
        } else {
            0.0
        };
        let reach = 3.0 + creative_reach + REACH_TOLERANCE;
        let eyes = attacker.eyes();
        let from = attacker.position.position();
        let direction = Rotation {
            pitch: 0.0,
            ..attacker.position.rotation()
        }
        .direction();
        let is_falling = attacker.position.is_falling();
        let is_sprinting = attacker.is_sprinting;
        let strength = attacker.strength();
        let weapon = attacker.inventory.hand(false).map(|stack| stack.facts());
        let damage = 1.0 + weapon.map_or(0.0, |weapon| weapon.attack_damage);
        let wear = weapon.map_or(0, |weapon| weapon.damage_per_attack);

        let entity = self.world.entities.get(&target);
        let victim = self.players.get(&target);
        let body = victim.map(|victim| victim.body());
        let Some(body) = body.or_else(|| entity.map(|entity| entity.body())) else {
            return;
        };
        if physics::distance_squared(&body, eyes) > reach * reach {
            return;
        }
        let is_item = entity.is_some_and(|entity| matches!(entity.kind, Kind::Item { .. }));
        if is_item || target == id {
            self.disconnect(id, INVALID_TARGET);
            return;
        }
        // Nobody can hit falling blocks.
        let Some(victim) = victim else {
            return;
        };
        let to = victim.position.position();
        let (motion, is_on_ground) = (victim.position.motion(), victim.position.is_on_ground());
        let turn = victim.position.rotation().yaw;

        let is_full = strength > 0.9;
        let is_sprint_hit = is_full && is_sprinting;
        let is_critical = is_full && is_falling && !is_sprinting;
        let mut damage = damage * (0.2 + strength * strength * 0.8);
        if is_critical {
            damage *= 1.5;
        }
        if let Some(attacker) = self.players.get_mut(&id) {
            attacker.since_swing = 0;
        }
        if is_sprint_hit {
            self.player_sound(id, "attack.knockback", 1.0, None);
        }
        let Some(hit) = self.hurt(target, Cause::Attack(id), damage) else {
            self.player_sound(id, "attack.nodamage", 1.0, None);
            return;
        };

        if hit.is_new {
            let mut back = Vec3::new(from.x - to.x, 0.0, from.z - to.z);
            if back.length_squared() < 1.0e-5 {
                let turn = self.world.random.fraction() * TAU;
                back = Vec3::new(turn.cos(), 0.0, turn.sin());
            }
            let away = back * (-1.0 / back.length_squared().sqrt());
            let mut motion = pushed(motion, away, PUSH, is_on_ground);
            if is_sprint_hit {
                motion = pushed(motion, direction, SPRINT_PUSH, is_on_ground);
            }
            if let Some(victim) = self.players.get_mut(&target) {
                let tilt = back.z.atan2(back.x).to_degrees() as f32 - turn;
                victim.send(&Clientbound::HurtAnimation {
                    entity: target,
                    yaw: tilt,
                });
                victim.send(&Clientbound::EntityMotion {
                    entity: target,
                    motion,
                });
            }
        }
        if is_sprint_hit && let Some(attacker) = self.players.get_mut(&id) {
            attacker.is_sprinting = false;
        }
        let sound = if is_critical {
            let chunk = waterlemon_common::BlockPos::from(to).into();
            let packet = Clientbound::CriticalHit { entity: target };
            self.world.show(chunk, None, &packet);
            "attack.crit"
        } else if is_full {
            "attack.strong"
        } else {
            "attack.weak"
        };
        self.player_sound(id, sound, 1.0, None);
        self.wear(id, 0, wear);
    }
}
