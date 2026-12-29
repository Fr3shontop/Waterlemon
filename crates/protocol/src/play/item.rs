//! Item stacks as clients see them.

use waterlemon_data::registries::DATA_COMPONENT_TYPE;

use crate::reader::{DecodeError, Reader};
use crate::writer::Writer;

/// The most changed properties of a stack that a client may send.
const MAX_COMPONENTS: usize = 256;

/// Several equal items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStack {
    /// ID in the registry `minecraft:item`.
    pub item: u16,
    /// At least 1.
    pub count: u8,
    /// How much a tool or armor is worn out.
    pub damage: u16,
}

fn damage_component() -> i32 {
    DATA_COMPONENT_TYPE
        .id("minecraft:damage")
        .unwrap_or(0)
        .into()
}

pub(super) fn write_stack(writer: &mut Writer, stack: Option<ItemStack>) {
    let Some(stack) = stack else {
        writer.var_int(0);
        return;
    };
    writer.var_int(stack.count.into());
    writer.var_int(stack.item.into());
    // Changed and removed properties.
    let is_damaged = stack.damage > 0;
    writer.var_int(is_damaged.into());
    writer.var_int(0);
    if is_damaged {
        writer.var_int(damage_component());
        writer.var_int(stack.damage.into());
    }
}

/// Reads a stack from the creative inventory. Properties other than the damage
/// are dropped.
pub(super) fn read_stack(reader: &mut Reader<'_>) -> Result<Option<ItemStack>, DecodeError> {
    let count = reader.var_int()?;
    if count == 0 {
        return Ok(None);
    }
    let count = u8::try_from(count).map_err(|_| DecodeError::InvalidValue("item count"))?;
    let item = read_item(reader)?;
    let changed = reader.count(MAX_COMPONENTS)?;
    let removed = reader.count(MAX_COMPONENTS)?;
    let mut damage = 0;
    for _ in 0..changed {
        let component = reader.var_int()?;
        let value = reader.byte_array()?;
        if component == damage_component() {
            let value = Reader::new(value).var_int()?;
            damage = u16::try_from(value).map_err(|_| DecodeError::InvalidValue("damage"))?;
        }
    }
    for _ in 0..removed {
        reader.var_int()?;
    }
    Ok(Some(ItemStack {
        item,
        count,
        damage,
    }))
}

/// What a client believes to be in a slot. It only sends hashes of the
/// properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedStack {
    pub item: u16,
    pub count: i32,
    /// The number of changed and removed properties.
    pub components: usize,
}

impl ExpectedStack {
    pub(super) fn read(reader: &mut Reader<'_>) -> Result<Option<Self>, DecodeError> {
        if !reader.bool()? {
            return Ok(None);
        }
        let item = read_item(reader)?;
        let count = reader.var_int()?;
        let changed = reader.count(MAX_COMPONENTS)?;
        for _ in 0..changed {
            reader.var_int()?;
            reader.i32()?;
        }
        let removed = reader.count(MAX_COMPONENTS)?;
        for _ in 0..removed {
            reader.var_int()?;
        }
        Ok(Some(Self {
            item,
            count,
            components: changed + removed,
        }))
    }

    /// Whether the client expects this stack.
    pub fn matches(expected: Option<Self>, stack: Option<ItemStack>) -> bool {
        expected
            == stack.map(|stack| Self {
                item: stack.item,
                count: stack.count.into(),
                components: usize::from(stack.damage > 0),
            })
    }
}

fn read_item(reader: &mut Reader<'_>) -> Result<u16, DecodeError> {
    u16::try_from(reader.var_int()?).map_err(|_| DecodeError::InvalidValue("item"))
}
