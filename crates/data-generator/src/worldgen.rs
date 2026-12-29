//! The parameters with which vanilla generates the overworld.
//!
//! The official data consists of hundreds of files that name each other. This
//! collects only what the overworld needs, in one compact file.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::replace;

use serde_json::{Map, Value, json};

use crate::Result;

/// The unit of the climate parameters
const CLIMATE_SCALE: f64 = 10_000.0;
const CLIMATE_PARAMETERS: [&str; 6] = [
    "temperature",
    "humidity",
    "continentalness",
    "erosion",
    "depth",
    "weirdness",
];
/// The fields of a biome that change blocks
const BIOME_FIELDS: [&str; 5] = [
    "temperature",
    "temperature_modifier",
    "has_precipitation",
    "carvers",
    "features",
];

/// Noises that the game uses for the surface without naming them in the data
const SURFACE_NOISES: [&str; 9] = [
    "surface",
    "surface_secondary",
    "clay_bands_offset",
    "badlands_pillar",
    "badlands_pillar_roof",
    "badlands_surface",
    "iceberg_pillar",
    "iceberg_pillar_roof",
    "iceberg_surface",
];

/// Features of these types are built from files that belong to Mojang.
const TEMPLATE_TYPES: [&str; 2] = ["template", "fossil"];

/// The kind of entries that a field of an entry names. Other names are those of
/// blocks, biomes, tags and types.
fn target(place: &Place) -> Option<&'static str> {
    Some(match (place.kind, place.field) {
        (_, "type" | "axis") => return None,
        (_, "noise") => "noise",
        ("density_function", _) | ("material_rule", "density" | "filler_gap" | "richness") => {
            "density_function"
        }
        ("material_rule", "if_true") => "material_condition",
        ("material_rule", _) if ["", "sequence", "then_run"].contains(&place.field) => {
            "material_rule"
        }
        ("biome", "carvers") => "carver",
        ("biome", "features") => "placed_feature",
        ("placed_feature", "feature") => "feature",
        // Features can contain others, which have a place if that is written
        // next to them.
        ("feature", "feature") if place.has_placement => "feature",
        ("feature", "feature" | "features" | "default" | "vegetation_feature")
        | ("feature", "feature_true" | "feature_false") => "placed_feature",
        ("feature", "data") if place.owner == "weighted_random_selector" => "placed_feature",
        ("feature", field) if field.ends_with("provider") || field == "to_place" => {
            "block_state_provider"
        }
        _ => return None,
    })
}

/// Where a value stands in the data
#[derive(Clone, Copy)]
struct Place<'a> {
    kind: &'a str,
    /// The type of the entry around it
    owner: &'a str,
    field: &'a str,
    has_placement: bool,
}

struct Collector<R> {
    /// Returns the official entry of a kind with a name.
    read: R,
    /// Entries by kind and name
    entries: BTreeMap<&'static str, BTreeMap<String, Value>>,
    /// Entries that need a template
    left_out: BTreeSet<(&'static str, String)>,
    /// Whether the entry that is read at the moment needs a template
    needs_template: bool,
}

impl<R: Fn(&str, &str) -> Result<Value>> Collector<R> {
    /// Adds an entry and everything that it names. Returns whether that works
    /// without a template.
    fn add(&mut self, kind: &'static str, name: &str) -> Result<bool> {
        if self.left_out.contains(&(kind, name.into())) {
            return Ok(false);
        }
        let entries = self.entries.entry(kind).or_default();
        if entries.contains_key(name) {
            return Ok(true);
        }
        // Also stops entries that name themselves.
        entries.insert(name.into(), Value::Null);
        let value = (self.read)(kind, name)?;
        let outer_needs_template = replace(&mut self.needs_template, false);
        let value = self.compact_entry(kind, "", value)?;
        let needs_template = replace(&mut self.needs_template, outer_needs_template);
        let entries = self.entries.entry(kind).or_default();
        if needs_template {
            entries.remove(name);
            self.left_out.insert((kind, name.into()));
        } else {
            entries.insert(name.into(), value);
        }
        Ok(!needs_template)
    }

    fn compact_entry(&mut self, kind: &str, field: &str, value: Value) -> Result<Value> {
        let place = Place {
            kind,
            owner: "",
            field,
            has_placement: false,
        };
        self.compact(place, value)
    }

    /// Leaves out what every name starts with, and writes block states as short
    /// as in commands.
    fn compact(&mut self, place: Place, value: Value) -> Result<Value> {
        Ok(match value {
            Value::String(text) => {
                let Some(name) = text.strip_prefix("minecraft:") else {
                    return Ok(text.replace("#minecraft:", "#").into());
                };
                match target(&place) {
                    // The few named ones take the place of their names, so that
                    // every name in such a field is that of a block.
                    Some(kind @ "block_state_provider") => {
                        let provider = (self.read)(kind, name)?;
                        return self.compact(place, provider);
                    }
                    Some(target) => self.needs_template |= !self.add(target, name)?,
                    None => {}
                }
                name.into()
            }
            Value::Array(values) => {
                let values = values.into_iter();
                let values = values.map(|value| self.compact(place, value));
                Value::Array(values.collect::<Result<_>>()?)
            }
            Value::Object(fields) => match state(&fields)? {
                Some(state) => state.into(),
                None => {
                    let owner = match fields.get("type") {
                        Some(Value::String(name)) => {
                            name.trim_start_matches("minecraft:").to_owned()
                        }
                        _ => place.owner.to_owned(),
                    };
                    self.needs_template |= TEMPLATE_TYPES.contains(&owner.as_str());
                    let has_placement = fields.contains_key("placement");
                    let fields = fields.into_iter().map(|(field, value)| {
                        let place = Place {
                            kind: place.kind,
                            owner: &owner,
                            field: &field,
                            has_placement,
                        };
                        let value = self.compact(place, value)?;
                        Ok((field, value))
                    });
                    Value::Object(fields.collect::<Result<_>>()?)
                }
            },
            value => value,
        })
    }
}

/// Block states look like `oak_log[axis=y]`.
fn state(fields: &Map<String, Value>) -> Result<Option<String>> {
    let Some(Value::String(name)) = fields.get("id") else {
        return Ok(None);
    };
    if fields.keys().any(|key| key != "id" && key != "properties") {
        return Ok(None);
    }
    let name = name.trim_start_matches("minecraft:");
    let Some(properties) = fields.get("properties") else {
        return Ok(Some(name.into()));
    };
    let properties = properties.as_object().ok_or("properties without names")?;
    let properties = properties.iter().map(|(name, value)| {
        let value = value.as_str().ok_or("a property that is not text")?;
        Ok(format!("{name}={value}"))
    });
    let properties = properties.collect::<Result<Vec<_>>>()?.join(",");
    Ok(Some(format!("{name}[{properties}]")))
}

/// Writes which biome belongs to which climate as small numbers: the ranges are
/// in a list of their own, and the points contain their positions in it.
fn climates(report: &Value) -> Result<(Vec<String>, String)> {
    let mut biomes = Vec::new();
    let mut ranges = Vec::new();
    let mut points = Vec::new();
    let position = |list: &mut Vec<String>, value: String| {
        let known = list.iter().position(|other| *other == value);
        known.unwrap_or_else(|| {
            list.push(value);
            list.len() - 1
        })
    };
    let report = report["biomes"].as_array().ok_or("no list of biomes")?;
    for entry in report {
        let biome = entry["biome"].as_str().ok_or("a biome without a name")?;
        let biome = biome.trim_start_matches("minecraft:").to_owned();
        let mut point = vec![position(&mut biomes, biome)];
        let parameters = &entry["parameters"];
        if parameters["offset"] != json!(0.0) {
            return Err("offsets of climates are not supported".into());
        }
        for name in CLIMATE_PARAMETERS {
            let (min, max) = match &parameters[name] {
                Value::Array(ends) if ends.len() == 2 => (&ends[0], &ends[1]),
                value => (value, value),
            };
            let quantized = |value: &Value| -> Result<i64> {
                let value = value.as_f64().ok_or_else(|| format!("no {name}"))?;
                Ok((value * CLIMATE_SCALE).round() as i64)
            };
            let range = format!("[{},{}]", quantized(min)?, quantized(max)?);
            point.push(position(&mut ranges, range));
        }
        points.push(serde_json::to_string(&point)?);
    }
    let text = format!(
        "{{\"biomes\":{},\n\"ranges\":[{}],\n\"points\":[\n{}\n]}}",
        serde_json::to_string(&biomes)?,
        ranges.join(","),
        points.join(",\n")
    );
    Ok((biomes, text))
}

/// `read` returns the official JSON for a kind of entries and a name, `climate`
/// is the report about the climates of the biomes. Features that need structure
/// templates are left out, but the biomes still name them.
pub fn render(read: impl Fn(&str, &str) -> Result<Value>, climate: &Value) -> Result<String> {
    let mut collector = Collector {
        read,
        entries: BTreeMap::new(),
        left_out: BTreeSet::new(),
        needs_template: false,
    };
    let mut official = (collector.read)("noise_settings", "overworld")?;
    let mut settings = Map::new();
    for (field, kind) in [
        ("noise_router", "density_function"),
        ("aquifers", "density_function"),
        ("material_rule", "material_rule"),
        ("noise", "settings"),
        ("sea_level", "settings"),
        ("default_block", "settings"),
        ("default_fluid", "settings"),
    ] {
        let value = official[field].take();
        if value.is_null() {
            return Err(format!("the settings have no {field}").into());
        }
        // The rule itself is a name, not a field of a rule.
        let place = if kind == field { "" } else { field };
        settings.insert(field.into(), collector.compact_entry(kind, place, value)?);
    }

    let target = spawn_target(&official["spawn_target"])?;
    settings.insert("spawn_target".into(), target);

    for name in SURFACE_NOISES {
        collector.add("noise", name)?;
    }

    let (biomes, climates) = climates(climate)?;
    let mut described = BTreeMap::new();
    for name in biomes {
        let mut official = (collector.read)("biome", &name)?;
        let mut biome = Map::new();
        for field in BIOME_FIELDS {
            let value = official[field].take();
            if !value.is_null() {
                biome.insert(
                    field.into(),
                    collector.compact_entry("biome", field, value)?,
                );
            }
        }
        described.insert(name, Value::Object(biome));
    }
    collector.entries.insert("biome", described);

    let mut text = String::from("{\"about\":\"Generated by waterlemon-data-generator\",\n");
    text += &format!("\"settings\":{},\n", serde_json::to_string(&settings)?);
    for (kind, entries) in &collector.entries {
        let entries = entries.iter().map(|(name, value)| {
            let value = serde_json::to_string(value)?;
            Ok(format!("\"{name}\":{value}"))
        });
        let entries = entries.collect::<Result<Vec<_>>>()?.join(",\n");
        text += &format!("\"{kind}\":{{\n{entries}\n}},\n");
    }
    text += &format!("\"climate\":{climates}}}\n");
    Ok(text)
}

/// Turns the climates in which the first players can start into lists of
/// functions with the wanted values. The router uses the same functions.
fn spawn_target(official: &Value) -> Result<Value> {
    let climates = official
        .as_array()
        .ok_or("the settings have no spawn_target")?;
    let climates = climates.iter().map(|climate| {
        let functions = climate
            .as_object()
            .ok_or("a spawn target is not an object")?;
        let functions = functions.iter();
        let functions =
            functions.map(|(name, range)| json!([name.trim_start_matches("minecraft:"), range]));
        Ok(Value::Array(functions.collect()))
    });
    climates.collect()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn read(kind: &str, name: &str) -> Result<Value> {
        Ok(match (kind, name) {
            ("noise_settings", "overworld") => json!({
                "noise_router": {"depth": "minecraft:depth"},
                "aquifers": {"lava": {"type": "minecraft:noise", "noise": "minecraft:lava"}},
                "noise": {"min_y": -64, "height": 384},
                "sea_level": 63,
                "spawn_target": [{"minecraft:depth": [-0.5, 1.0]}],
                "default_block": "minecraft:stone",
                "default_fluid": {"id": "minecraft:water", "properties": {"level": "0"}},
                "material_rule": "minecraft:overworld",
                "debug_functions": ["minecraft:not_needed"],
            }),
            ("density_function", "depth") => json!({
                "type": "minecraft:add", "left": "minecraft:y", "right": "minecraft:depth",
            }),
            ("density_function", "y") => json!({"type": "minecraft:gradient", "axis": "y"}),
            ("noise", "lava") => json!({"base_octave": -1}),
            ("noise", name) if SURFACE_NOISES.contains(&name) => json!({"base_octave": -2}),
            ("biome", "plains") => json!({
                "temperature": 0.8, "carvers": ["minecraft:cave"], "effects": {"sky": 1},
                "features": [["minecraft:well"], ["minecraft:trees"]],
            }),
            ("carver", "cave") => json!({"replaceable": "#minecraft:cave_replaceables"}),
            ("material_rule", "overworld") => json!({
                "type": "minecraft:sequence", "sequence": ["minecraft:vein", {
                    "type": "minecraft:condition", "if_true": "minecraft:on_floor",
                    "then_run": {"type": "minecraft:block", "result_state": "minecraft:sand"},
                }],
            }),
            ("material_rule", "vein") => json!({
                "type": "minecraft:ore_vein", "density": "minecraft:y", "ore_block": "minecraft:y",
            }),
            ("material_condition", "on_floor") => json!({"type": "minecraft:stone_depth"}),
            ("placed_feature", "trees") => json!({
                "feature": "minecraft:trees", "placement": [{"type": "minecraft:biome"}],
            }),
            ("feature", "trees") => json!({
                "type": "minecraft:weighted_random_selector", "features": [
                    {"data": "minecraft:oak", "weight": 2},
                    {"data": {"feature": "minecraft:birch", "placement": []}, "weight": 1},
                ],
            }),
            ("placed_feature", "oak") => json!({"feature": "minecraft:oak", "placement": []}),
            ("feature", "oak") => json!({
                "type": "minecraft:tree", "below_trunk_provider": "minecraft:soil",
                "trunk_provider": {"id": "minecraft:oak_log", "properties": {"axis": "y"}},
            }),
            ("feature", "birch") => json!({
                "type": "minecraft:simple_block", "to_place": {
                    "type": "minecraft:weighted",
                    "entries": [{"data": "minecraft:birch_leaves", "weight": 1}],
                },
            }),
            ("placed_feature", "well") => json!({"feature": "minecraft:well", "placement": []}),
            ("feature", "well") => json!({
                "type": "minecraft:sequence", "features": [{"feature": {
                    "type": "minecraft:template", "templates": [{"data": "minecraft:well"}],
                }, "placement": []}],
            }),
            ("block_state_provider", "soil") => json!({"id": "minecraft:dirt"}),
            _ => return Err(format!("nobody asked for {kind} {name}").into()),
        })
    }

    fn climate(offset: f64) -> Value {
        json!({"biomes": [{"biome": "minecraft:plains", "parameters": {
            "temperature": [-0.45, 0.2], "humidity": [-0.45, 0.2], "continentalness": 0.7799,
            "erosion": 0.0, "depth": 0.0, "weirdness": 1.0, "offset": offset,
        }}]})
    }

    #[test]
    fn only_what_the_overworld_needs_is_collected() {
        let text = render(read, &climate(0.0)).expect("complete data");

        let expected = r##"{"about":"Generated by waterlemon-data-generator",
"settings":{"aquifers":{"lava":{"noise":"lava","type":"noise"}},"default_block":"stone","default_fluid":"water[level=0]","material_rule":"overworld","noise":{"height":384,"min_y":-64},"noise_router":{"depth":"depth"},"sea_level":63,"spawn_target":[[["depth",[-0.5,1.0]]]]},
"biome":{
"plains":{"carvers":["cave"],"features":[["well"],["trees"]],"temperature":0.8}
},
"carver":{
"cave":{"replaceable":"#cave_replaceables"}
},
"density_function":{
"depth":{"left":"y","right":"depth","type":"add"},
"y":{"axis":"y","type":"gradient"}
},
"feature":{
"birch":{"to_place":{"entries":[{"data":"birch_leaves","weight":1}],"type":"weighted"},"type":"simple_block"},
"oak":{"below_trunk_provider":"dirt","trunk_provider":"oak_log[axis=y]","type":"tree"},
"trees":{"features":[{"data":"oak","weight":2},{"data":{"feature":"birch","placement":[]},"weight":1}],"type":"weighted_random_selector"}
},
"material_condition":{
"on_floor":{"type":"stone_depth"}
},
"material_rule":{
"overworld":{"sequence":["vein",{"if_true":"on_floor","then_run":{"result_state":"sand","type":"block"},"type":"condition"}],"type":"sequence"},
"vein":{"density":"y","ore_block":"y","type":"ore_vein"}
},
"noise":{
"badlands_pillar":{"base_octave":-2},
"badlands_pillar_roof":{"base_octave":-2},
"badlands_surface":{"base_octave":-2},
"clay_bands_offset":{"base_octave":-2},
"iceberg_pillar":{"base_octave":-2},
"iceberg_pillar_roof":{"base_octave":-2},
"iceberg_surface":{"base_octave":-2},
"lava":{"base_octave":-1},
"surface":{"base_octave":-2},
"surface_secondary":{"base_octave":-2}
},
"placed_feature":{
"oak":{"feature":"oak","placement":[]},
"trees":{"feature":"trees","placement":[{"type":"biome"}]}
},
"climate":{"biomes":["plains"],
"ranges":[[-4500,2000],[7799,7799],[0,0],[10000,10000]],
"points":[
[0,0,0,1,2,2,3]
]}}
"##;
        assert_eq!(text, expected);
        serde_json::from_str::<Value>(&text).expect("valid JSON");
    }

    #[test]
    fn unknown_structures_are_rejected() {
        let error = render(read, &climate(0.5)).expect_err("an offset");
        assert_eq!(error.to_string(), "offsets of climates are not supported");

        let error = render(read, &json!({"biomes": [{"biome": 1}]})).expect_err("no name");
        assert_eq!(error.to_string(), "a biome without a name");

        let incomplete = |kind: &str, name: &str| {
            let mut value = read(kind, name)?;
            if let Some(fields) = value.as_object_mut() {
                fields.remove("sea_level");
            }
            Ok(value)
        };
        let error = render(incomplete, &climate(0.0)).expect_err("no sea level");
        assert_eq!(error.to_string(), "the settings have no sea_level");
    }
}
