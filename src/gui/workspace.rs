//! What a workspace file and the collections hold, and how they are written as JSON.

use goats::cubiomes::Pos;
use goats::filter::SeedInfo;
use serde_json::{json, Map, Value};

/// Written into every file; raised when the layout changes in a way older programs cannot read.
const FORMAT: u64 = 1;

/// A found seed with what the filters recorded about it.
#[derive(Clone)]
pub struct SavedSeed {
    pub seed: i64,
    /// Seconds it took to find.
    pub took: Option<f64>,
    pub info: SeedInfo,
}

/// A search and its results.
#[derive(Clone, Default)]
pub struct SavedRun {
    /// The filter code the search ran with, which may differ from the form by now.
    pub code: String,
    pub checked: u64,
    pub seconds: f64,
    /// Seconds each seed was expected to take.
    pub expected: Option<f64>,
    pub seeds: Vec<SavedSeed>,
}

/// The open map and where it looks.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedMap {
    pub seed: i64,
    pub nether: bool,
    pub center: [f32; 2],
    pub blocks_per_point: f32,
    /// Names of the structure kinds switched off.
    pub hidden: Vec<String>,
}

/// Everything a workspace file holds.
#[derive(Clone, Default)]
pub struct Saved {
    /// The filter form, as a filter code.
    pub code: String,
    pub run: Option<SavedRun>,
    pub map: Option<SavedMap>,
}

fn pos(p: Pos) -> Value {
    json!([p.x, p.z])
}

fn list(positions: &[Pos]) -> Value {
    Value::Array(positions.iter().copied().map(pos).collect())
}

fn read_pos(value: &Value) -> Option<Pos> {
    let pair = value.as_array()?;
    Some(Pos {
        x: i32::try_from(pair.first()?.as_i64()?).ok()?,
        z: i32::try_from(pair.get(1)?.as_i64()?).ok()?,
    })
}

fn read_list(value: Option<&Value>) -> Vec<Pos> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(read_pos).collect())
        .unwrap_or_default()
}

fn int(value: Option<&Value>) -> i32 {
    value
        .and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0)
}

fn seed_to_json(saved: &SavedSeed) -> Value {
    let info = &saved.info;
    let mut object = Map::new();
    object.insert("seed".into(), json!(saved.seed));
    if let Some(took) = saved.took {
        object.insert("seconds".into(), json!(took));
    }
    object.insert("spawn".into(), pos(info.spawn_point));
    for (name, positions) in [
        ("treasures", info.buried_treasures.as_slice()),
        ("shipwrecks", info.shipwrecks.as_slice()),
        ("portals", info.ruined_portal.as_slice()),
        ("villages", info.villages.as_slice()),
        ("jungle_temples", info.jungle_temples.as_slice()),
        ("desert_temples", info.desert_temples.as_slice()),
        ("magma_ravines", info.magma_ravines.as_slice()),
        ("lava_pools", info.lava_pools.as_slice()),
        ("bastions", info.bastions.as_slice()),
        ("fortresses", info.fortresses.as_slice()),
    ] {
        if !positions.is_empty() {
            object.insert(name.into(), list(positions));
        }
    }
    let loot = info.bt_loot;
    if loot != Default::default() {
        object.insert(
            "treasure_loot".into(),
            json!({
                "iron": loot.iron, "gold": loot.gold, "tnt": loot.tnt,
                "emerald": loot.emerald, "diamond": loot.diamond, "food": loot.food,
            }),
        );
    }
    Value::Object(object)
}

fn seed_from_json(value: &Value) -> Option<SavedSeed> {
    let seed = value.get("seed")?.as_i64()?;
    let mut info = SeedInfo::default();
    if let Some(spawn) = value.get("spawn").and_then(read_pos) {
        info.spawn_point = spawn;
    }
    macro_rules! fill {
        ($($name:literal => $field:ident),+) => {
            $(for p in read_list(value.get($name)) { info.$field.push(p); })+
        };
    }
    fill!(
        "treasures" => buried_treasures, "shipwrecks" => shipwrecks, "villages" => villages,
        "jungle_temples" => jungle_temples, "desert_temples" => desert_temples,
        "magma_ravines" => magma_ravines, "lava_pools" => lava_pools,
        "bastions" => bastions, "fortresses" => fortresses
    );
    info.ruined_portal = read_list(value.get("portals")).first().copied();
    if let Some(loot) = value.get("treasure_loot") {
        info.bt_loot.iron = int(loot.get("iron"));
        info.bt_loot.gold = int(loot.get("gold"));
        info.bt_loot.tnt = int(loot.get("tnt"));
        info.bt_loot.emerald = int(loot.get("emerald"));
        info.bt_loot.diamond = int(loot.get("diamond"));
        info.bt_loot.food = int(loot.get("food"));
    }
    let took = value.get("seconds").and_then(Value::as_f64);
    Some(SavedSeed { seed, took, info })
}

impl SavedRun {
    pub fn to_value(&self) -> Value {
        json!({
            "filter": self.code,
            "checked": self.checked,
            "seconds": self.seconds,
            "expected": self.expected,
            "seeds": self.seeds.iter().map(seed_to_json).collect::<Vec<_>>(),
        })
    }
}

impl Saved {
    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("goats_workspace".into(), json!(FORMAT));
        object.insert("filter".into(), json!(self.code));
        if let Some(run) = &self.run {
            object.insert("search".into(), run.to_value());
        }
        if let Some(map) = &self.map {
            object.insert(
                "map".into(),
                json!({
                    "seed": map.seed,
                    "nether": map.nether,
                    "center": map.center,
                    "blocks_per_point": map.blocks_per_point,
                    "hidden": map.hidden,
                }),
            );
        }
        Value::Object(object)
    }

    pub fn from_value(value: &Value) -> Result<Saved, String> {
        let format = value
            .get("goats_workspace")
            .and_then(Value::as_u64)
            .ok_or("this is not a GoATS workspace file")?;
        if format > FORMAT {
            return Err("this workspace was saved by a newer GoATS".into());
        }
        let text = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_owned);
        let code = text(value.get("filter")).ok_or("the workspace has no filter")?;
        let run = value.get("search").map(|search| SavedRun {
            code: text(search.get("filter")).unwrap_or_else(|| code.clone()),
            checked: search.get("checked").and_then(Value::as_u64).unwrap_or(0),
            seconds: search.get("seconds").and_then(Value::as_f64).unwrap_or(0.0),
            expected: search.get("expected").and_then(Value::as_f64),
            seeds: search
                .get("seeds")
                .and_then(Value::as_array)
                .map(|seeds| seeds.iter().filter_map(seed_from_json).collect())
                .unwrap_or_default(),
        });
        let map = value.get("map").and_then(|map| {
            let center = map.get("center")?.as_array()?;
            Some(SavedMap {
                seed: map.get("seed")?.as_i64()?,
                nether: map.get("nether").and_then(Value::as_bool).unwrap_or(false),
                center: [center.first()?.as_f64()? as f32, center.get(1)?.as_f64()? as f32],
                blocks_per_point: map.get("blocks_per_point")?.as_f64()? as f32,
                hidden: map
                    .get("hidden")
                    .and_then(Value::as_array)
                    .map(|names| names.iter().filter_map(|name| text(Some(name))).collect())
                    .unwrap_or_default(),
            })
        });
        Ok(Saved { code, run, map })
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.to_value()).unwrap_or_default()
    }

    pub fn from_json(json: &str) -> Result<Saved, String> {
        let value: Value = serde_json::from_str(json).map_err(|_| "this is not a GoATS workspace file")?;
        Saved::from_value(&value)
    }
}

/// A seed kept in a collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub seed: i64,
    /// The minor Minecraft version it was found for: 21 is 1.21.
    pub version: i64,
    pub note: String,
    /// What the filters found, as shown in the seed list.
    pub details: String,
}

/// A named list of seeds, kept by the program across workspaces.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    pub seeds: Vec<Entry>,
}

impl Collection {
    /// Adds a seed unless it is already there. Returns whether it was added.
    pub fn add(&mut self, entry: Entry) -> bool {
        if self.seeds.iter().any(|e| e.seed == entry.seed) {
            return false;
        }
        self.seeds.push(entry);
        true
    }

    /// One seed per line.
    pub fn to_text(&self) -> String {
        self.seeds.iter().map(|e| format!("{}\n", e.seed)).collect()
    }

    pub fn to_csv(&self) -> String {
        let mut csv = String::from("seed,version,note,details\n");
        for e in &self.seeds {
            let quote = |text: &str| format!("\"{}\"", text.replace('"', "\"\""));
            csv += &format!(
                "{},{},{},{}\n",
                e.seed,
                goats::filter::version_name(e.version),
                quote(&e.note),
                quote(&e.details)
            );
        }
        csv
    }
}

/// The seeds in a text or CSV file: the first number of each line. Other lines are skipped.
pub fn seeds_from_text(text: &str) -> Vec<i64> {
    text.lines()
        .filter_map(|line| {
            let first = line.split([',', ';', '\t', ' ']).find(|part| !part.is_empty())?;
            first.trim_matches('"').parse().ok()
        })
        .collect()
}

pub fn collections_to_json(collections: &[Collection]) -> String {
    let list: Vec<Value> = collections
        .iter()
        .map(|c| {
            let seeds: Vec<Value> = c
                .seeds
                .iter()
                .map(|e| json!({"seed": e.seed, "version": e.version, "note": e.note, "details": e.details}))
                .collect();
            json!({"name": c.name, "seeds": seeds})
        })
        .collect();
    json!({"goats_collections": FORMAT, "collections": list}).to_string()
}

pub fn collections_from_json(json: &str) -> Vec<Collection> {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let text = |value: Option<&Value>| value.and_then(Value::as_str).unwrap_or("").to_owned();
    value
        .get("collections")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|c| Collection {
                    name: text(c.get("name")),
                    seeds: c
                        .get("seeds")
                        .and_then(Value::as_array)
                        .map(|seeds| {
                            seeds
                                .iter()
                                .filter_map(|e| {
                                    Some(Entry {
                                        seed: e.get("seed")?.as_i64()?,
                                        version: e.get("version").and_then(Value::as_i64).unwrap_or(0),
                                        note: text(e.get("note")),
                                        details: text(e.get("details")),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Saved {
        let mut info = SeedInfo::default();
        info.spawn_point = Pos { x: -40, z: 88 };
        info.buried_treasures.push(Pos { x: 9, z: -7 });
        info.buried_treasures.push(Pos { x: 25, z: 9 });
        info.ruined_portal = Some(Pos { x: 100, z: -200 });
        info.fortresses.push(Pos { x: -64, z: 32 });
        info.bt_loot.iron = 25;
        info.bt_loot.food = 6;
        Saved {
            code: "form".into(),
            run: Some(SavedRun {
                code: "searched".into(),
                checked: 5_000_000_000,
                seconds: 12.5,
                expected: Some(2.5),
                seeds: vec![
                    SavedSeed {
                        seed: i64::MIN,
                        took: None,
                        info,
                    },
                    SavedSeed {
                        seed: i64::MAX,
                        took: Some(1.25),
                        info: SeedInfo::default(),
                    },
                ],
            }),
            map: Some(SavedMap {
                seed: i64::MIN,
                nether: true,
                center: [12.5, -300.0],
                blocks_per_point: 0.5,
                hidden: vec!["Village".into()],
            }),
        }
    }

    #[test]
    fn a_workspace_survives_saving() {
        let saved = sample();
        let read = Saved::from_json(&saved.to_json()).unwrap();
        assert_eq!(read.code, "form");
        assert_eq!(read.map, saved.map);
        let (run, before) = (read.run.unwrap(), saved.run.unwrap());
        assert_eq!(
            (run.code.as_str(), run.checked, run.seconds),
            ("searched", 5_000_000_000, 12.5)
        );
        assert_eq!(run.seeds.len(), 2);
        for (a, b) in run.seeds.iter().zip(&before.seeds) {
            assert_eq!(a.seed, b.seed);
            assert_eq!(format!("{:?}", a.info), format!("{:?}", b.info));
        }
    }

    #[test]
    fn other_files_are_refused() {
        assert!(Saved::from_json("hello").is_err());
        assert!(Saved::from_json("{\"filter\": \"x\"}").is_err());
        assert!(Saved::from_json("{\"goats_workspace\": 99, \"filter\": \"x\"}").is_err());
        // Only the filter is required.
        let small = Saved::from_json("{\"goats_workspace\": 1, \"filter\": \"x\"}").unwrap();
        assert!(small.run.is_none() && small.map.is_none());
    }

    #[test]
    fn collections_survive_saving_and_export() {
        let mut collection = Collection {
            name: "Best \"ones\"".into(),
            seeds: Vec::new(),
        };
        let entry = Entry {
            seed: -5,
            version: 21,
            note: "a, b".into(),
            details: "Treasure (9, -7)".into(),
        };
        assert!(collection.add(entry.clone()));
        assert!(!collection.add(entry));
        let all = vec![collection.clone(), Collection::default()];
        assert_eq!(collections_from_json(&collections_to_json(&all)), all);
        assert_eq!(collection.to_text(), "-5\n");
        assert_eq!(
            collection.to_csv(),
            "seed,version,note,details\n-5,1.21,\"a, b\",\"Treasure (9, -7)\"\n"
        );
        assert_eq!(seeds_from_text(&collection.to_csv()), vec![-5]);
        assert_eq!(
            seeds_from_text("12\n\n  -34  note\nword\n\"56\",x\n"),
            vec![12, -34, 56]
        );
    }
}
