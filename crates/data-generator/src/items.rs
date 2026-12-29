//! What items can do and what blocks leave behind.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::facts::PlacedItem;
use crate::registries::Registry;
use crate::tags::Tag;
use crate::{HEADER, Result};

/// Finds the numeric IDs behind names and tags.
pub struct Names<'a> {
    pub registry: &'a Registry,
    pub tags: &'a [Tag],
}

impl Names<'_> {
    fn id(&self, name: &str) -> Result<usize> {
        let position = self.registry.entries.iter().position(|entry| entry == name);
        Ok(position.ok_or_else(|| format!("unknown entry {name}"))?)
    }

    /// Reads a name, a tag with `#` or a list of both. The result is sorted.
    fn ids(&self, value: &Value) -> Result<Vec<usize>> {
        let mut ids = match value {
            Value::Array(values) => {
                let ids: Result<Vec<_>> = values.iter().map(|value| self.ids(value)).collect();
                ids?.concat()
            }
            _ => match text(value)?.strip_prefix('#') {
                Some(name) => {
                    let tag = self.tags.iter().find(|tag| tag.name == name);
                    let tag = tag.ok_or_else(|| format!("unknown tag {name}"))?;
                    tag.entries.clone()
                }
                None => vec![self.id(text(value)?)?],
            },
        };
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }
}

/// Returns the code with the facts of all items. `placed` tells what each of
/// them places and `components` returns its report.
pub fn render(
    items: &Registry,
    blocks: &Names<'_>,
    placed: &[PlacedItem],
    placements: &[Vec<Option<i16>>],
    components: impl Fn(&str) -> Result<Value>,
) -> Result<String> {
    if placed.len() != items.entries.len() {
        return Err("the facts have another number of items".into());
    }
    let mut code = format!(
        "{HEADER}\nuse crate::{{EquipmentSlot, ItemFacts, NOWHERE as NO, Placement, Tool, ToolRule}};\n\n\
        /// In the order of the item registry.\npub static ITEM_FACTS: [ItemFacts; {}] = [\n",
        items.entries.len()
    );
    let mut tools = Lists::new("TOOL_BLOCKS", "u16");
    for (name, placed) in items.entries.iter().zip(placed) {
        let report = components(name)?;
        let components = object(field(&report, "components")?)?;
        code += &format!("    {},\n", item(components, placed, blocks, &mut tools)?);
    }
    code += "];\n";
    for (index, states) in placements.iter().enumerate() {
        code += &format!("\nstatic PLACEMENT_{index}: Placement = Placement([\n");
        // A line for every direction in which a player looks.
        for line in states.chunks(8) {
            let line = line.iter().map(|state| match state {
                Some(state) => state.to_string(),
                None => "NO".into(),
            });
            code += &format!("    {},\n", line.collect::<Vec<_>>().join(", "));
        }
        code += "]);\n";
    }
    Ok(code + &tools.code)
}

fn item(
    components: &Map<String, Value>,
    placed: &PlacedItem,
    blocks: &Names<'_>,
    lists: &mut Lists,
) -> Result<String> {
    let integer = |name: &str, default| match components.get(name) {
        Some(value) => value.as_u64().ok_or("not a number"),
        None => Ok(default),
    };
    let name = components.get("minecraft:item_name").ok_or("no name")?;
    let name = field(name, "translate")?;
    let is_named_like_block = text(name)?.starts_with("block.");
    let max_count = integer("minecraft:max_stack_size", 1)?;
    let max_damage = integer("minecraft:max_damage", 0)?;

    let mut attributes = HashMap::new();
    if let Some(Value::Array(modifiers)) = components.get("minecraft:attribute_modifiers") {
        for modifier in modifiers {
            // Armor of animals protects nobody else.
            if text(field(modifier, "slot")?)? != "body" {
                let name = text(field(modifier, "type")?)?;
                *attributes.entry(name).or_insert(0.0) += number(field(modifier, "amount")?)?;
            }
        }
    }
    let attribute = |name: &str| attributes.get(name).copied().unwrap_or(0.0) as f32;

    let slot = match components.get("minecraft:equippable") {
        Some(equippable) => match text(field(equippable, "slot")?)? {
            "head" => "Some(EquipmentSlot::Head)",
            "chest" => "Some(EquipmentSlot::Chest)",
            "legs" => "Some(EquipmentSlot::Legs)",
            "feet" => "Some(EquipmentSlot::Feet)",
            "offhand" => "Some(EquipmentSlot::OffHand)",
            _ => "None",
        },
        None => "None",
    };
    let tool = match components.get("minecraft:tool") {
        Some(tool) => {
            let rules = tool.get("rules").and_then(Value::as_array);
            let rules = rules.map_or(&[][..], Vec::as_slice).iter().map(|rule| {
                let blocks = lists.add(blocks.ids(field(rule, "blocks")?)?);
                let speed = match rule.get("speed") {
                    Some(speed) => format!("Some({:?})", number(speed)? as f32),
                    None => "None".into(),
                };
                let is_correct = rule.get("correct_for_drops").and_then(Value::as_bool);
                Ok(format!(
                    "ToolRule {{ blocks: {blocks}, speed: {speed}, is_correct: {is_correct:?} }}"
                ))
            });
            let rules: Result<Vec<_>> = rules.collect();
            let speed = tool.get("default_mining_speed").map_or(Ok(1.0), number)?;
            let damage = tool.get("damage_per_block").map_or(Ok(1.0), number)?;
            let breaks_in_creative = tool.get("can_destroy_blocks_in_creative");
            let breaks_in_creative = breaks_in_creative.is_none_or(|value| value == true);
            format!(
                "Some(Tool {{ speed: {:?}, damage_per_block: {damage}, \
                breaks_in_creative: {breaks_in_creative}, rules: &[{}] }})",
                speed as f32,
                rules?.join(", ")
            )
        }
        None => "None".into(),
    };
    let damage_per_attack = match components.get("minecraft:weapon") {
        Some(weapon) => {
            let damage = weapon.get("item_damage_per_attack");
            damage.map_or(Ok(1.0), number)?
        }
        None => 0.0,
    };
    let PlacedItem {
        block,
        other_block,
        tries_all_sides,
        needs_dry_place,
        ..
    } = placed;
    let placement = match placed.placement {
        Some(index) => format!("Some(&PLACEMENT_{index})"),
        None => "None".into(),
    };
    Ok(format!(
        "ItemFacts {{ is_named_like_block: {is_named_like_block}, max_count: {max_count}, \
        max_damage: {max_damage}, block: {block:?}, other_block: {other_block:?}, placement: {placement}, \
        tries_all_sides: {tries_all_sides}, needs_dry_place: {needs_dry_place}, slot: {slot}, \
        armor: {:?}, toughness: {:?}, attack_damage: {:?}, attack_speed: {:?}, \
        damage_per_attack: {damage_per_attack}, tool: {tool} }}",
        attribute("minecraft:armor"),
        attribute("minecraft:armor_toughness"),
        attribute("minecraft:attack_damage"),
        attribute("minecraft:attack_speed"),
    ))
}

/// Returns the code with the drops of all blocks. `tables` has the parsed loot
/// table of every block. Enchantments, explosions and the content of containers
/// are left out.
pub fn render_drops(tables: &[Option<Value>], items: &Names<'_>) -> Result<String> {
    let mut code = format!(
        "{HEADER}\nuse crate::{{Amount, Condition, Count, Drop, Pool}};\n\n\
        /// In the order of the block registry.\npub static BLOCK_DROPS: [&[Pool]; {}] = [\n",
        tables.len()
    );
    let mut lists = Lists::new("DROP_TOOLS", "u16");
    for table in tables {
        let pools = table.as_ref().and_then(|table| table.get("pools"));
        let pools = pools
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let pools: Result<Vec<_>> = pools
            .iter()
            .map(|value| pool(value, items, &mut lists))
            .collect();
        code += &format!("    &[{}],\n", pools?.join(", "));
    }
    Ok(code + "];\n" + &lists.code)
}

fn pool(pool: &Value, items: &Names<'_>, lists: &mut Lists) -> Result<String> {
    if number(field(pool, "rolls")?)? != 1.0 {
        return Err("a pool is rolled more than once".into());
    }
    let mut drops = Vec::new();
    let conditions = condition_of(pool, items, lists)?;
    let counts = counts_of(pool, items, lists)?;
    let [entry] = field(pool, "entries")?
        .as_array()
        .ok_or("no list")?
        .as_slice()
    else {
        return Err("a pool has several entries".into());
    };
    add_entry(entry, &conditions, &counts, items, lists, &mut drops)?;
    Ok(format!("&[{}]", drops.join(", ")))
}

/// Adds an item, or all of nested alternatives. The first possible one counts.
fn add_entry(
    entry: &Value,
    conditions: &[String],
    counts: &[String],
    items: &Names<'_>,
    lists: &mut Lists,
    drops: &mut Vec<String>,
) -> Result<()> {
    let conditions = [conditions, &condition_of(entry, items, lists)?].concat();
    match text(field(entry, "type")?)? {
        "minecraft:alternatives" => {
            for child in field(entry, "children")?.as_array().ok_or("no list")? {
                add_entry(child, &conditions, counts, items, lists, drops)?;
            }
        }
        "minecraft:item" => {
            let item = items.id(text(field(entry, "name")?)?)?;
            let counts = [&counts_of(entry, items, lists)?, counts].concat();
            drops.push(format!(
                "Drop {{ item: {item}, conditions: &[{}], counts: &[{}] }}",
                conditions.join(", "),
                counts.join(", ")
            ));
        }
        // The sherds of a pot.
        "minecraft:dynamic" => {}
        other => return Err(format!("unknown entry {other}").into()),
    }
    Ok(())
}

fn condition_of(value: &Value, items: &Names<'_>, lists: &mut Lists) -> Result<Vec<String>> {
    match value.get("condition") {
        Some(value) => condition(value, items, lists),
        None => Ok(Vec::new()),
    }
}

/// Returns conditions that must all be met.
fn condition(value: &Value, items: &Names<'_>, lists: &mut Lists) -> Result<Vec<String>> {
    if let Value::String(name) = value {
        return match name.as_str() {
            "minecraft:tool/can_silk_touch" => Ok(vec!["Condition::Never".into()]),
            "minecraft:tool/can_shear" => {
                let tools = lists.add(vec![items.id("minecraft:shears")?]);
                Ok(vec![format!("Condition::Tool({tools})")])
            }
            other => Err(format!("unknown predicate {other}").into()),
        };
    }
    let mut all = |name| -> Result<Vec<Vec<String>>> {
        let terms = field(value, name)?.as_array().ok_or("no list")?;
        terms
            .iter()
            .map(|term| condition(term, items, lists))
            .collect()
    };
    Ok(match text(field(value, "type")?)? {
        "minecraft:survives_explosion"
        // The upper half of a plant is there as long as the lower one.
        | "minecraft:location_check"
        | "minecraft:entity_properties" => Vec::new(),
        "minecraft:all_of" => all("terms")?.concat(),
        "minecraft:any_of" => {
            let terms: Vec<_> = all("terms")?
                .iter()
                .map(|term| format!("&[{}]", term.join(", ")))
                .collect();
            vec![format!("Condition::Any(&[{}])", terms.join(", "))]
        }
        "minecraft:inverted" => {
            let term = condition(field(value, "term")?, items, lists)?;
            vec![format!("Condition::Not(&[{}])", term.join(", "))]
        }
        "minecraft:match_block" => {
            let state = value.get("state").map_or(Ok(Map::new()), |state| object(state).cloned())?;
            let state = state.iter().map(|(name, value)| {
                Ok(format!("Condition::State({name:?}, {:?})", text(value)?))
            });
            state.collect::<Result<_>>()?
        }
        "minecraft:match_tool" => {
            let tools = items.ids(field(field(value, "predicate")?, "items")?)?;
            vec![format!("Condition::Tool({})", lists.add(tools))]
        }
        "minecraft:random_chance" => {
            vec![format!("Condition::Chance({:?})", number(field(value, "chance")?)?)]
        }
        // The first one is for tools without the enchantment.
        "minecraft:table_bonus" => {
            let chances = field(value, "chances")?.as_array().ok_or("no list")?;
            let chance = number(chances.first().ok_or("no chances")?)?;
            vec![format!("Condition::Chance({chance:?})")]
        }
        other => return Err(format!("unknown condition {other}").into()),
    })
}

fn counts_of(value: &Value, items: &Names<'_>, lists: &mut Lists) -> Result<Vec<String>> {
    let modifiers = match value.get("modifier") {
        Some(Value::Array(modifiers)) => modifiers.as_slice(),
        Some(modifier) => std::slice::from_ref(modifier),
        None => &[],
    };
    let mut counts = Vec::new();
    for modifier in modifiers {
        let change = match text(field(modifier, "type")?)? {
            "minecraft:set_count" => {
                let amount = amount(field(modifier, "count")?)?;
                let is_added = modifier.get("add").and_then(Value::as_bool);
                let kind = if is_added == Some(true) { "Add" } else { "Set" };
                format!("Count::{kind}({amount})")
            }
            "minecraft:limit_count" => {
                let limit = field(modifier, "limit")?;
                let min = limit.get("min").map_or(Ok(0.0), number)?;
                let max = limit.get("max").map_or(Ok(f64::from(i32::MAX)), number)?;
                format!("Count::Limit({min}, {max})")
            }
            "minecraft:apply_bonus" => match text(field(modifier, "formula")?)? {
                "minecraft:binomial_with_bonus_count" => {
                    let parameters = field(modifier, "parameters")?;
                    let n = number(field(parameters, "extra")?)?;
                    let p = number(field(parameters, "probability")?)?;
                    format!("Count::Add(Amount::Binomial({n}, {p:?}))")
                }
                // They change nothing without the enchantment.
                "minecraft:ore_drops" | "minecraft:uniform_bonus_count" => continue,
                other => return Err(format!("unknown formula {other}").into()),
            },
            "minecraft:explosion_decay" | "minecraft:copy_components" | "minecraft:copy_state" => {
                continue;
            }
            other => return Err(format!("unknown modifier {other}").into()),
        };
        let conditions = condition_of(modifier, items, lists)?;
        counts.push(format!("(&[{}], {change})", conditions.join(", ")));
    }
    Ok(counts)
}

fn amount(value: &Value) -> Result<String> {
    if value.is_number() {
        return Ok(format!("Amount::Fixed({})", number(value)?));
    }
    let part = |name| number(field(value, name)?);
    Ok(match text(field(value, "type")?)? {
        "minecraft:uniform" => format!("Amount::Uniform({}, {})", part("min")?, part("max")?),
        "minecraft:binomial" => format!("Amount::Binomial({}, {:?})", part("n")?, part("p")?),
        other => return Err(format!("unknown amount {other}").into()),
    })
}

fn field<'a>(value: &'a Value, name: &str) -> Result<&'a Value> {
    Ok(value
        .get(name)
        .ok_or_else(|| format!("no field {name} in {value}"))?)
}

fn text(value: &Value) -> Result<&str> {
    Ok(value
        .as_str()
        .ok_or_else(|| format!("not a text: {value}"))?)
}

fn number(value: &Value) -> Result<f64> {
    Ok(value
        .as_f64()
        .ok_or_else(|| format!("not a number: {value}"))?)
}

fn object(value: &Value) -> Result<&Map<String, Value>> {
    Ok(value
        .as_object()
        .ok_or_else(|| format!("not an object: {value}"))?)
}

/// Lists of numbers in the code. Equal ones are only there once.
struct Lists {
    name: &'static str,
    kind: &'static str,
    known: HashMap<Vec<usize>, usize>,
    code: String,
}

impl Lists {
    fn new(name: &'static str, kind: &'static str) -> Self {
        Self {
            name,
            kind,
            known: HashMap::new(),
            code: String::new(),
        }
    }

    fn add(&mut self, ids: Vec<usize>) -> String {
        let next = self.known.len();
        let Self { name, kind, .. } = self;
        let index = *self.known.entry(ids).or_insert_with_key(|ids| {
            let count = ids.len();
            self.code += &format!("\nstatic {name}_{next}: [{kind}; {count}] = {ids:?};\n");
            next
        });
        format!("&{name}_{index}")
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use serde_json::json;

    use super::*;

    fn registry(entries: &[&str]) -> Registry {
        Registry {
            name: "test".into(),
            entries: entries.iter().map(|entry| (*entry).into()).collect(),
        }
    }

    #[test]
    fn items_know_their_block_and_tools_their_rules() {
        let items = registry(&["air", "wheat_seeds", "pickaxe", "stone"]);
        let blocks = registry(&["air", "stone", "wheat"]);
        let tags = [Tag {
            name: "mineable".into(),
            entries: vec![1],
        }];
        let names = Names {
            registry: &blocks,
            tags: &tags,
        };
        let block = |block| PlacedItem {
            block,
            ..PlacedItem::default()
        };
        let torch = PlacedItem {
            block: Some(1),
            other_block: Some(0),
            placement: Some(0),
            tries_all_sides: true,
            needs_dry_place: false,
        };
        let placed = [None, Some(2), None].map(block);
        let placed = Vec::from_iter(placed.into_iter().chain([torch]));
        let placements = [vec![Some(-1), None, Some(0)]];
        let code = render(&items, &names, &placed, &placements, |name| {
            Ok(match name {
                "pickaxe" => json!({"components": {
                    "minecraft:item_name": {"translate": "item.minecraft.pickaxe"},
                    "minecraft:max_damage": 59,
                    "minecraft:attribute_modifiers": [
                        {"type": "minecraft:attack_damage", "amount": 1.0, "slot": "mainhand"},
                        {"type": "minecraft:armor", "amount": 9.0, "slot": "body"},
                    ],
                    "minecraft:tool": {"can_destroy_blocks_in_creative": false, "rules": [
                        {"blocks": "#mineable", "correct_for_drops": true, "speed": 2.0},
                        {"blocks": "wheat"},
                    ]},
                }}),
                _ => json!({"components": {
                    "minecraft:item_name": {"translate": format!("block.minecraft.{name}")},
                    "minecraft:max_stack_size": 64,
                }}),
            })
        })
        .expect("valid");
        assert!(code.contains("[ItemFacts; 4]"));
        let lines: Vec<_> = code
            .lines()
            .filter(|line| line.contains("max_count"))
            .collect();
        for (line, block) in lines.iter().zip([
            "block: None, other_block: None, placement: None",
            "block: Some(2), other_block: None, placement: None",
            "block: None, other_block: None, placement: None",
            "block: Some(1), other_block: Some(0), placement: Some(&PLACEMENT_0), tries_all_sides: true",
        ]) {
            assert!(line.contains(block), "{line}");
        }
        assert!(code.contains("PLACEMENT_0: Placement = Placement([\n    -1, NO, 0,\n]);"));
        assert!(lines[1].contains("is_named_like_block: true, max_count: 64"));
        assert!(lines[2].contains("is_named_like_block: false, max_count: 1, max_damage: 59"));
        assert!(lines[2].contains("armor: 0.0"));
        assert!(lines[2].contains("attack_damage: 1.0"));
        assert!(lines[2].contains(
            "breaks_in_creative: false, \
            rules: &[ToolRule { blocks: &TOOL_BLOCKS_0, speed: Some(2.0), is_correct: Some(true) }, \
            ToolRule { blocks: &TOOL_BLOCKS_1, speed: None, is_correct: None }]"
        ));
        assert!(code.contains("static TOOL_BLOCKS_0: [u16; 1] = [1];"));
    }

    fn drops(table: Value) -> Result<String> {
        let items = registry(&["stick", "minecraft:shears"]);
        let names = Names {
            registry: &items,
            tags: &[],
        };
        let code = render_drops(&[None, Some(table)], &names)?;
        let line = code.lines().rfind(|line| line.starts_with("    &["));
        Ok(line.expect("a line").into())
    }

    #[test]
    fn drops_keep_their_order_and_conditions() {
        let code = drops(json!({"pools": [{
            "rolls": 1,
            "condition": {"type": "minecraft:survives_explosion"},
            "entries": [{"type": "minecraft:alternatives", "children": [
                {"type": "minecraft:item", "name": "stick", "condition": {
                    "type": "minecraft:any_of",
                    "terms": ["minecraft:tool/can_shear", "minecraft:tool/can_silk_touch"],
                }},
                {"type": "minecraft:item", "name": "minecraft:shears", "modifier": [
                    {"type": "minecraft:set_count", "add": true,
                        "count": {"type": "minecraft:uniform", "min": 1, "max": 2}},
                    {"type": "minecraft:explosion_decay"},
                ], "condition": {"type": "minecraft:table_bonus", "chances": [0.5, 0.75]}},
            ]}],
        }]}));
        assert_eq!(
            code.expect("valid"),
            "    &[&[Drop { item: 0, conditions: \
            &[Condition::Any(&[&[Condition::Tool(&DROP_TOOLS_0)], &[Condition::Never]])], counts: &[] }, \
            Drop { item: 1, conditions: &[Condition::Chance(0.5)], \
            counts: &[(&[], Count::Add(Amount::Uniform(1, 2)))] }]],"
        );
    }

    #[test]
    fn unknown_parts_of_loot_tables_are_rejected() {
        for table in [
            json!({"pools": [{"rolls": 2, "entries": [{"type": "minecraft:item", "name": "stick"}]}]}),
            json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:magic"}]}]}),
            json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:item", "name": "rock"}]}]}),
            json!({"pools": [{"rolls": 1, "condition": {"type": "minecraft:full_moon"},
                "entries": [{"type": "minecraft:item", "name": "stick"}]}]}),
        ] {
            assert!(drops(table).is_err());
        }
    }
}
