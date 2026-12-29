//! What the arguments of commands mean.

use uuid::Uuid;
use waterlemon_common::{Rotation, Vec3};
use waterlemon_data::registries::ITEM;
use waterlemon_protocol::play::{ArgumentType, GameMode};

use crate::reader::{CommandError, Reader};

/// The permission to use `@a` and the like. Without it, players can only affect
/// others whose names they know.
pub const SELECTORS: &str = "server.selectors";

/// The longest name of a player
const MAX_NAME_LENGTH: usize = 16;

/// A valid argument. What it means can depend on who uses the command.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Integer(i32),
    /// For [`ArgumentType::Word`] and [`ArgumentType::Text`]
    Text(String),
    Entities(Selector),
    /// Players who do not have to be online
    Profiles(Selector),
    /// For [`ArgumentType::Position`] and [`ArgumentType::BlockPosition`]
    Position(Coordinates),
    Rotation(Turn),
    /// An ID in the registry `minecraft:item`
    Item(u16),
    GameMode(GameMode),
    /// In ticks
    Time(i32),
}

/// Whom a command affects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    /// `@a`
    AllPlayers,
    /// `@p`
    NearestPlayer,
    /// `@r`
    RandomPlayer,
    /// `@s`, who runs the command
    Own,
    /// `@e`
    AllEntities,
    /// `@n`
    NearestEntity,
    /// Not checked, because only the game knows the players.
    Name(String),
    Id(Uuid),
}

impl Selector {
    fn is_single(&self) -> bool {
        !matches!(self, Self::AllPlayers | Self::AllEntities)
    }

    /// Whether it can find something else than a player.
    fn includes_entities(&self) -> bool {
        matches!(
            self,
            Self::Own | Self::AllEntities | Self::NearestEntity | Self::Id(_)
        )
    }
}

/// A place in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Coordinates {
    /// `1 ~ ~-3`: a tilde adds the own position.
    World([Coordinate; 3]),
    /// `^1 ^2 ^3`: as seen by who runs the command
    View { left: f64, up: f64, forwards: f64 },
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Coordinate {
    value: f64,
    is_relative: bool,
}

/// The two angles of [`ArgumentType::Rotation`]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    yaw: Coordinate,
    pitch: Coordinate,
}

impl Coordinate {
    fn resolve(self, own: f64) -> f64 {
        if self.is_relative {
            own + self.value
        } else {
            self.value
        }
    }
}

impl Coordinates {
    /// Nobody has checked yet whether the result is inside of the world.
    pub fn position(&self, from: Vec3, view: Rotation) -> Vec3 {
        match *self {
            Self::World([x, y, z]) => {
                Vec3::new(x.resolve(from.x), y.resolve(from.y), z.resolve(from.z))
            }
            Self::View { left, up, forwards } => {
                let ahead = view.direction();
                let straight_up = Rotation {
                    pitch: view.pitch - 90.0,
                    ..view
                };
                let above = straight_up.direction();
                // The cross product of both, turned around.
                let side = Vec3::new(
                    ahead.z * above.y - ahead.y * above.z,
                    ahead.x * above.z - ahead.z * above.x,
                    ahead.y * above.x - ahead.x * above.y,
                );
                from + ahead * forwards + above * up + side * left
            }
        }
    }
}

impl Turn {
    #[expect(clippy::cast_possible_truncation, reason = "angles are not that exact")]
    pub fn rotation(&self, own: Rotation) -> Rotation {
        Rotation {
            yaw: self.yaw.resolve(own.yaw.into()) as f32,
            pitch: self.pitch.resolve(own.pitch.into()) as f32,
        }
    }
}

/// Reads an argument. `may` tells whether a permission is given.
pub(crate) fn read(
    kind: ArgumentType,
    reader: &mut Reader<'_>,
    may: &dyn Fn(&str) -> bool,
) -> Result<Value, CommandError> {
    Ok(match kind {
        ArgumentType::Integer { min, max } => {
            let start = *reader;
            let value: i32 = reader.take_number("int")?;
            let error = |key: &'static str, limit: i32| {
                Err(start.error(key, &[&limit.to_string(), &value.to_string()]))
            };
            if value < min {
                return error("argument.integer.low", min);
            }
            if value > max {
                return error("argument.integer.big", max);
            }
            Value::Integer(value)
        }
        ArgumentType::Word => Value::Text(reader.take_word().into()),
        ArgumentType::Text => Value::Text(reader.take_rest().into()),
        ArgumentType::Entities {
            is_single,
            only_players,
        } => {
            let selector = read_selector(reader, may)?;
            // Vanilla always marks the whole command.
            let error = |key: &'static str| Err(CommandError::new(key, &[], 0));
            if is_single && !selector.is_single() {
                return error(if only_players {
                    "argument.player.toomany"
                } else {
                    "argument.entity.toomany"
                });
            }
            if only_players && selector.includes_entities() && selector != Selector::Own {
                return error("argument.player.entities");
            }
            Value::Entities(selector)
        }
        ArgumentType::Profiles if reader.peek() == Some('@') => {
            let selector = read_selector(reader, may)?;
            if selector.includes_entities() {
                return Err(reader.error("argument.player.entities", &[]));
            }
            Value::Profiles(selector)
        }
        ArgumentType::Profiles => {
            let name = reader.take_until_space();
            Value::Profiles(match Uuid::try_parse(name) {
                Ok(id) => Selector::Id(id),
                Err(_) => Selector::Name(name.into()),
            })
        }
        ArgumentType::BlockPosition => Value::Position(read_coordinates(reader, true)?),
        ArgumentType::Position => Value::Position(read_coordinates(reader, false)?),
        ArgumentType::Rotation => Value::Rotation(read_turn(reader)?),
        ArgumentType::Item => Value::Item(read_item(reader)?),
        ArgumentType::GameMode => {
            let name = reader.take_word();
            let mode = GameMode::from_name(name);
            Value::GameMode(mode.ok_or_else(|| reader.error("argument.gamemode.invalid", &[name]))?)
        }
        ArgumentType::Time { min } => Value::Time(read_time(reader, min)?),
    })
}

fn read_selector(
    reader: &mut Reader<'_>,
    may: &dyn Fn(&str) -> bool,
) -> Result<Selector, CommandError> {
    let start = *reader;
    if reader.skip_if('@') {
        if !may(SELECTORS) {
            return Err(start.error("argument.entity.selector.not_allowed", &[]));
        }
        let after_at = *reader;
        let Some(kind) = reader.peek() else {
            return Err(after_at.error("argument.entity.selector.missing", &[]));
        };
        reader.skip();
        return Ok(match kind {
            'a' => Selector::AllPlayers,
            'p' => Selector::NearestPlayer,
            'r' => Selector::RandomPlayer,
            's' => Selector::Own,
            'e' => Selector::AllEntities,
            'n' => Selector::NearestEntity,
            other => {
                let name = format!("@{other}");
                return Err(after_at.error("argument.entity.selector.unknown", &[&name]));
            }
        });
    }
    let name = reader.take_string()?;
    if let Ok(id) = Uuid::try_parse(&name) {
        return Ok(Selector::Id(id));
    }
    if name.is_empty() || name.encode_utf16().count() > MAX_NAME_LENGTH {
        return Err(start.error("argument.entity.invalid", &[]));
    }
    Ok(Selector::Name(name))
}

fn read_coordinates(reader: &mut Reader<'_>, is_block: bool) -> Result<Coordinates, CommandError> {
    let start = *reader;
    let incomplete = "argument.pos3d.incomplete";
    if reader.peek() == Some('^') {
        let [left, up, forwards] = read_numbers(reader, incomplete, |reader, _| {
            if reader.is_at_end() {
                return Err(reader.error("argument.pos.missing.double", &[]));
            }
            if !reader.skip_if('^') {
                return Err(start.error("argument.pos.mixed", &[]));
            }
            if reader.is_at_space_or_end() {
                return Ok(0.0);
            }
            reader.take_number("double")
        })?;
        return Ok(Coordinates::View { left, up, forwards });
    }
    read_numbers(reader, incomplete, |reader, index| {
        let is_height = index == 1;
        read_coordinate(reader, is_block, !is_block && !is_height)
    })
    .map(Coordinates::World)
}

/// Reads one number after the other, with single spaces between them.
fn read_numbers<T: Copy + Default, const N: usize>(
    reader: &mut Reader<'_>,
    incomplete: &'static str,
    read: impl Fn(&mut Reader<'_>, usize) -> Result<T, CommandError>,
) -> Result<[T; N], CommandError> {
    let start = *reader;
    let mut numbers = [T::default(); N];
    for (index, number) in numbers.iter_mut().enumerate() {
        if index > 0 && !reader.skip_if(' ') {
            return Err(start.error(incomplete, &[]));
        }
        *number = read(reader, index)?;
    }
    Ok(numbers)
}

/// Reads a number that can start with a tilde. Whole numbers get the middle of
/// the block if `is_centered`.
fn read_coordinate(
    reader: &mut Reader<'_>,
    is_block: bool,
    is_centered: bool,
) -> Result<Coordinate, CommandError> {
    match reader.peek() {
        Some('^') => return Err(reader.error("argument.pos.mixed", &[])),
        None if is_block => return Err(reader.error("argument.pos.missing.int", &[])),
        None => return Err(reader.error("argument.pos.missing.double", &[])),
        Some(_) => {}
    }
    let is_relative = reader.skip_if('~');
    let start = *reader;
    let mut value = if reader.is_at_space_or_end() {
        0.0
    } else if is_block && !is_relative {
        reader.take_number::<i32>("int")?.into()
    } else {
        reader.take_number("double")?
    };
    if is_centered && !is_relative && !start.text_to(*reader).contains('.') {
        value += 0.5;
    }
    Ok(Coordinate { value, is_relative })
}

fn read_turn(reader: &mut Reader<'_>) -> Result<Turn, CommandError> {
    let [yaw, pitch] = read_numbers(reader, "argument.rotation.incomplete", |reader, _| {
        read_coordinate(reader, false, false)
    })?;
    Ok(Turn { yaw, pitch })
}

fn read_item(reader: &mut Reader<'_>) -> Result<u16, CommandError> {
    let start = *reader;
    let is_part = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "_:/.-".contains(c);
    let text = reader.take_while(is_part);
    let (namespace, path) = match text.split_once(':') {
        Some(("", path)) => ("minecraft", path),
        Some(parts) => parts,
        None => ("minecraft", text),
    };
    if path.contains(':') {
        return Err(start.error("argument.id.invalid", &[]));
    }
    let name = format!("{namespace}:{path}");
    let error = || start.error("argument.item.id.invalid", &[&name]);
    ITEM.id(&name).ok_or_else(error)
}

/// Reads a number of ticks, or of seconds or days with a unit.
fn read_time(reader: &mut Reader<'_>, min: i32) -> Result<i32, CommandError> {
    let value: f32 = reader.take_number("float")?;
    let ticks_per_unit = match reader.take_word() {
        "" | "t" => 1.0,
        "s" => 20.0,
        "d" => 24000.0,
        _ => return Err(reader.error("argument.time.invalid_unit", &[])),
    };
    // Rounds a half up like Java. Numbers that are too large become the limit.
    #[expect(clippy::cast_possible_truncation, reason = "see above")]
    let ticks = (f64::from(value * ticks_per_unit) + 0.5).floor() as i32;
    if ticks < min {
        let limits = [&*min.to_string(), &*ticks.to_string()];
        return Err(reader.error("argument.time.tick_count_too_low", &limits));
    }
    Ok(ticks)
}
