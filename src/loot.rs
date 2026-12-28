//! Contents of loot chests, rolled the way the game does from a chest's loot table seed.
//! The tables are those of Minecraft 1.21 to 1.21.4 and of 1.21.11.

use crate::cubiomes::{self, biome, mc, Generator, Pos};
use crate::filter::RpEnchant;
use crate::filters::shipwreck::ship_layout;
use crate::rng::{xoroshiro_feature_rng, JavaRng};
use std::fmt;

/// What follows the choice of an entry.
#[derive(Clone, Copy)]
pub(crate) enum Then {
    /// One item.
    Single,
    /// A stack of min..=max items.
    Stack(i32, i32),
    /// One item with a random enchantment.
    Enchanted,
    /// A suspicious stew: its effect and duration are rolled.
    Stew,
}

/// A pool entry: weight, item ("" for nothing) and what follows.
pub(crate) struct Entry(pub(crate) i32, pub(crate) &'static str, pub(crate) Then);

pub struct Pool {
    pub(crate) rolls: (i32, i32),
    pub(crate) entries: &'static [Entry],
}

/// Items of one kind in a chest.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stack {
    pub item: &'static str,
    /// Enchantment and level.
    pub enchant: Option<(&'static str, i32)>,
    pub count: i32,
}

impl fmt::Display for Stack {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.enchant {
            Some((enchant, level)) => write!(f, "{}[{enchant} {level}]={}", self.item, self.count),
            None => write!(f, "{}={}", self.item, self.count),
        }
    }
}

const HEAD: u16 = 1;
const CHEST: u16 = 2;
const LEGS: u16 = 4;
const FEET: u16 = 8;
const SWORD: u16 = 16;
const AXE: u16 = 32;
const HOE: u16 = 64;
const SHOVEL: u16 = 128;
const PICKAXE: u16 = 256;
const BOOK: u16 = 512;
const ARMOR: u16 = HEAD | CHEST | LEGS | FEET;
const TOOLS: u16 = AXE | HOE | SHOVEL | PICKAXE;
const ALL: u16 = ARMOR | SWORD | TOOLS;
/// An enchantment that came after 1.21.4.
const LATER: u16 = 1024;

/// The enchantments random loot can have, in the game's order: name, highest level, items.
const ENCHANTMENTS: [(&str, i32, u16); 40] = [
    ("protection", 4, ARMOR),
    ("fire_protection", 4, ARMOR),
    ("feather_falling", 4, FEET),
    ("blast_protection", 4, ARMOR),
    ("projectile_protection", 4, ARMOR),
    ("respiration", 3, HEAD),
    ("aqua_affinity", 1, HEAD),
    ("thorns", 3, ARMOR),
    ("depth_strider", 3, FEET),
    ("sharpness", 5, SWORD | AXE),
    ("smite", 5, SWORD | AXE),
    ("bane_of_arthropods", 5, SWORD | AXE),
    ("knockback", 2, SWORD),
    ("fire_aspect", 2, SWORD),
    ("looting", 3, SWORD),
    ("sweeping_edge", 3, SWORD),
    ("efficiency", 5, TOOLS),
    ("silk_touch", 1, TOOLS),
    ("unbreaking", 3, ALL),
    ("fortune", 3, TOOLS),
    ("power", 5, 0),
    ("punch", 2, 0),
    ("flame", 1, 0),
    ("infinity", 1, 0),
    ("luck_of_the_sea", 3, 0),
    ("lure", 3, 0),
    ("loyalty", 3, 0),
    ("impaling", 5, 0),
    ("riptide", 3, 0),
    ("channeling", 1, 0),
    ("multishot", 1, 0),
    ("quick_charge", 3, 0),
    ("piercing", 4, 0),
    ("density", 5, 0),
    ("breach", 4, 0),
    ("lunge", 3, LATER),
    ("binding_curse", 1, ARMOR),
    ("vanishing_curse", 1, ALL),
    ("frost_walker", 2, FEET),
    ("mending", 1, ALL),
];

/// The enchanted items of portal chests. Filter codes hold positions in this list.
pub const GOLDEN_ITEMS: [&str; 9] = [
    "golden_sword",
    "golden_axe",
    "golden_pickaxe",
    "golden_shovel",
    "golden_hoe",
    "golden_helmet",
    "golden_chestplate",
    "golden_leggings",
    "golden_boots",
];

/// The item with this number, from 1 on, in a filter code.
pub fn golden_item(number: i32) -> Option<&'static str> {
    GOLDEN_ITEMS.get(usize::try_from(number).ok()?.checked_sub(1)?).copied()
}

/// The enchantment with this number, from 1 on, in a filter code. The numbers are saved, so a
/// new enchantment must not shift those of golden items.
pub fn enchantment_name(number: i32) -> Option<&'static str> {
    Some(ENCHANTMENTS.get(usize::try_from(number).ok()?.checked_sub(1)?)?.0)
}

pub(crate) fn looting_sword(level: i32) -> RpEnchant {
    let looting = ENCHANTMENTS.iter().position(|e| e.0 == "looting");
    RpEnchant {
        item: 1,
        enchant: looting.map_or(0, |index| index as i32 + 1),
        level,
    }
}

/// The enchantments a golden item of a portal chest can have, or any of them for item 0:
/// number, name and highest level.
pub fn portal_enchantments(item: i32) -> Vec<(i32, &'static str, i32)> {
    let class = match golden_item(item) {
        Some(item) => item_class(item),
        None => ALL,
    };
    let numbered = ENCHANTMENTS.iter().zip(1..);
    numbered
        .filter(|((_, _, items), _)| items & class != 0)
        .map(|(&(name, max_level, _), number)| (number, name, max_level))
        .collect()
}

fn item_class(item: &str) -> u16 {
    const CLASSES: [(&str, u16); 10] = [
        ("_helmet", HEAD),
        ("_chestplate", CHEST),
        ("_leggings", LEGS),
        ("_boots", FEET),
        ("_sword", SWORD),
        ("_axe", AXE),
        ("_hoe", HOE),
        ("_shovel", SHOVEL),
        ("_pickaxe", PICKAXE),
        ("book", BOOK),
    ];
    CLASSES
        .iter()
        .find(|(suffix, _)| item.ends_with(suffix))
        .map_or(0, |&(_, class)| class)
}

/// Mth.nextInt: no random call when there is nothing to choose.
fn between(rng: &mut JavaRng, min: i32, max: i32) -> i32 {
    if min >= max {
        min
    } else {
        min + rng.next_int(max - min + 1)
    }
}

/// The enchantments an item can get, each as likely as the others, with their highest level.
pub(crate) fn enchantments(item: &str, mc_version: i32) -> Vec<(&'static str, i32)> {
    let class = item_class(item);
    let later = mc_version >= mc::MC_1_21_11;
    ENCHANTMENTS
        .iter()
        .filter(|(_, _, items)| (later || items & LATER == 0) && (class == BOOK || items & class != 0))
        .map(|&(name, max_level, _)| (name, max_level))
        .collect()
}

fn enchant(rng: &mut JavaRng, item: &str, mc_version: i32) -> (&'static str, i32) {
    let fitting = enchantments(item, mc_version);
    let (name, max_level) = fitting[rng.next_int(fitting.len() as i32) as usize];
    (name, between(rng, 1, max_level))
}

/// Rolls a loot table. Stacks of the same item are added up and sorted by name.
pub fn roll(table: Table, loot_table_seed: i64, mc_version: i32) -> Vec<Stack> {
    let mut rng = JavaRng::new(loot_table_seed);
    let mut stacks: Vec<Stack> = Vec::new();

    for pool in table.into_iter().flatten() {
        let total: i32 = pool.entries.iter().map(|entry| entry.0).sum();
        for _ in 0..between(&mut rng, pool.rolls.0, pool.rolls.1) {
            let mut value = if pool.entries.len() == 1 {
                0
            } else {
                rng.next_int(total)
            };
            let mut entries = pool.entries.iter();
            let &Entry(_, item, then) = entries
                .find(|entry| {
                    value -= entry.0;
                    value < 0
                })
                .expect("the value is below the total weight");
            if item.is_empty() {
                continue;
            }

            let mut stack = Stack {
                item,
                enchant: None,
                count: 1,
            };
            match then {
                Then::Single => {}
                Then::Stack(min, max) => stack.count = between(&mut rng, min, max),
                Then::Enchanted => {
                    stack.enchant = Some(enchant(&mut rng, item, mc_version));
                    if item == "book" {
                        stack.item = "enchanted_book";
                    }
                }
                Then::Stew => rng.skip(2),
            }

            match stacks
                .iter_mut()
                .find(|s| s.item == stack.item && s.enchant == stack.enchant)
            {
                Some(same) => same.count += stack.count,
                None => stacks.push(stack),
            }
        }
    }

    stacks.sort();
    stacks
}

use Then::{Enchanted, Single, Stew};

const fn stack(weight: i32, item: &'static str, min: i32, max: i32) -> Entry {
    Entry(weight, item, Then::Stack(min, max))
}

const COAST_TRIM: Pool = Pool {
    rolls: (1, 1),
    entries: &[
        Entry(5, "", Single),
        stack(1, "coast_armor_trim_smithing_template", 2, 2),
    ],
};

pub const SHIPWRECK_SUPPLY: &[Pool] = &[
    Pool {
        rolls: (3, 10),
        entries: &[
            stack(8, "paper", 1, 12),
            stack(7, "potato", 2, 6),
            stack(7, "moss_block", 1, 4),
            stack(7, "poisonous_potato", 2, 6),
            stack(7, "carrot", 4, 8),
            stack(7, "wheat", 8, 21),
            Entry(10, "suspicious_stew", Stew),
            stack(6, "coal", 2, 8),
            stack(5, "rotten_flesh", 5, 24),
            stack(2, "pumpkin", 1, 3),
            stack(2, "bamboo", 1, 3),
            stack(3, "gunpowder", 1, 5),
            stack(1, "tnt", 1, 2),
            Entry(3, "leather_helmet", Enchanted),
            Entry(3, "leather_chestplate", Enchanted),
            Entry(3, "leather_leggings", Enchanted),
            Entry(3, "leather_boots", Enchanted),
        ],
    },
    COAST_TRIM,
];

pub const SHIPWRECK_TREASURE: &[Pool] = &[
    Pool {
        rolls: (3, 6),
        entries: &[
            stack(90, "iron_ingot", 1, 5),
            stack(10, "gold_ingot", 1, 5),
            stack(40, "emerald", 1, 5),
            Entry(5, "diamond", Single),
            Entry(5, "experience_bottle", Single),
        ],
    },
    Pool {
        rolls: (2, 5),
        entries: &[
            stack(50, "iron_nugget", 1, 10),
            stack(10, "gold_nugget", 1, 10),
            stack(20, "lapis_lazuli", 1, 10),
        ],
    },
    COAST_TRIM,
];

pub const SHIPWRECK_MAP: &[Pool] = &[
    Pool {
        rolls: (1, 1),
        entries: &[Entry(1, "filled_map", Single)],
    },
    Pool {
        rolls: (3, 3),
        entries: &[
            Entry(1, "compass", Single),
            Entry(1, "map", Single),
            Entry(1, "clock", Single),
            stack(20, "paper", 1, 10),
            stack(10, "feather", 1, 5),
            stack(5, "book", 1, 5),
        ],
    },
    COAST_TRIM,
];

pub const RUINED_PORTAL: &[Pool] = &[Pool {
    rolls: (4, 8),
    entries: &[
        stack(40, "obsidian", 1, 2),
        stack(40, "flint", 1, 4),
        stack(40, "iron_nugget", 9, 18),
        Entry(40, "flint_and_steel", Single),
        Entry(40, "fire_charge", Single),
        Entry(15, "golden_apple", Single),
        stack(15, "gold_nugget", 4, 24),
        Entry(15, "golden_sword", Enchanted),
        Entry(15, "golden_axe", Enchanted),
        Entry(15, "golden_hoe", Enchanted),
        Entry(15, "golden_shovel", Enchanted),
        Entry(15, "golden_pickaxe", Enchanted),
        Entry(15, "golden_boots", Enchanted),
        Entry(15, "golden_chestplate", Enchanted),
        Entry(15, "golden_helmet", Enchanted),
        Entry(15, "golden_leggings", Enchanted),
        stack(5, "glistering_melon_slice", 4, 12),
        Entry(5, "golden_horse_armor", Single),
        Entry(5, "light_weighted_pressure_plate", Single),
        stack(5, "golden_carrot", 4, 12),
        Entry(5, "clock", Single),
        stack(5, "gold_ingot", 2, 8),
        Entry(1, "bell", Single),
        Entry(1, "enchanted_golden_apple", Single),
        stack(1, "gold_block", 1, 2),
    ],
}];

const PYRAMID_JUNK: Pool = Pool {
    rolls: (4, 4),
    entries: &[
        stack(10, "bone", 1, 8),
        stack(10, "gunpowder", 1, 8),
        stack(10, "rotten_flesh", 1, 8),
        stack(10, "string", 1, 8),
        stack(10, "sand", 1, 8),
    ],
};

const DUNE_TRIM: Pool = Pool {
    rolls: (1, 1),
    entries: &[
        Entry(6, "", Single),
        stack(1, "dune_armor_trim_smithing_template", 2, 2),
    ],
};

pub const DESERT_PYRAMID: &[Pool] = &[
    Pool {
        rolls: (2, 4),
        entries: &[
            stack(5, "diamond", 1, 3),
            stack(15, "iron_ingot", 1, 5),
            stack(15, "gold_ingot", 2, 7),
            stack(15, "emerald", 1, 3),
            stack(25, "bone", 4, 6),
            stack(25, "spider_eye", 1, 3),
            stack(25, "rotten_flesh", 3, 7),
            Entry(20, "saddle", Single),
            Entry(15, "iron_horse_armor", Single),
            Entry(10, "golden_horse_armor", Single),
            Entry(5, "diamond_horse_armor", Single),
            Entry(20, "book", Enchanted),
            Entry(20, "golden_apple", Single),
            Entry(2, "enchanted_golden_apple", Single),
            Entry(15, "", Single),
        ],
    },
    PYRAMID_JUNK,
    DUNE_TRIM,
];

/// 1.21.11: leather instead of the saddle, and copper horse armor.
pub const DESERT_PYRAMID_LATER: &[Pool] = &[
    Pool {
        rolls: (2, 4),
        entries: &[
            stack(5, "diamond", 1, 3),
            stack(15, "iron_ingot", 1, 5),
            stack(15, "gold_ingot", 2, 7),
            stack(15, "emerald", 1, 3),
            stack(25, "bone", 4, 6),
            stack(25, "spider_eye", 1, 3),
            stack(25, "rotten_flesh", 3, 7),
            stack(20, "leather", 1, 5),
            Entry(15, "copper_horse_armor", Single),
            Entry(15, "iron_horse_armor", Single),
            Entry(10, "golden_horse_armor", Single),
            Entry(5, "diamond_horse_armor", Single),
            Entry(20, "book", Enchanted),
            Entry(20, "golden_apple", Single),
            Entry(2, "enchanted_golden_apple", Single),
            Entry(15, "", Single),
        ],
    },
    PYRAMID_JUNK,
    DUNE_TRIM,
];

/// 1.21.11: one more pick in every shipwreck chest.
const NAUTILUS_ARMOR: &[Pool] = &[Pool {
    rolls: (1, 1),
    entries: &[
        Entry(148, "", Single),
        Entry(20, "copper_nautilus_armor", Single),
        Entry(10, "iron_nautilus_armor", Single),
        Entry(5, "golden_nautilus_armor", Single),
        Entry(2, "diamond_nautilus_armor", Single),
    ],
}];

/// 1.21.11: one more pick in the portal chest.
const LODESTONE: &[Pool] = &[Pool {
    rolls: (1, 1),
    entries: &[Entry(1, "", Single), stack(2, "lodestone", 1, 2)],
}];

/// A loot table: its pools, and those a later release added.
pub type Table = [&'static [Pool]; 2];

/// The table of a chest by its name in the game ("shipwreck_supply", ...), as of a version.
pub fn table(name: &str, mc_version: i32) -> Option<Table> {
    let later = mc_version >= mc::MC_1_21_11;
    let added = |pools: &'static [Pool]| if later { pools } else { &[] };
    Some(match name {
        "shipwreck_supply" => [SHIPWRECK_SUPPLY, added(NAUTILUS_ARMOR)],
        "shipwreck_treasure" => [SHIPWRECK_TREASURE, added(NAUTILUS_ARMOR)],
        "shipwreck_map" => [SHIPWRECK_MAP, added(NAUTILUS_ARMOR)],
        "ruined_portal" => [RUINED_PORTAL, added(LODESTONE)],
        "desert_pyramid" if later => [DESERT_PYRAMID_LATER, &[]],
        "desert_pyramid" => [DESERT_PYRAMID, &[]],
        _ => return None,
    })
}

/// Rolls the chest with a table name at a loot table seed.
fn roll_named(name: &str, loot_table_seed: i64, mc_version: i32) -> Vec<Stack> {
    table(name, mc_version).map_or(Vec::new(), |table| roll(table, loot_table_seed, mc_version))
}

/// A chest of a structure.
#[derive(Clone, Debug)]
pub struct Chest {
    pub name: &'static str,
    /// Block position.
    pub pos: Pos,
    pub loot_table_seed: i64,
    pub items: Vec<Stack>,
}

/// How many of an item a structure's chests hold together.
pub fn count(chests: &[Chest], item: &str) -> i32 {
    chests
        .iter()
        .flat_map(|chest| &chest.items)
        .filter(|stack| stack.item == item)
        .map(|stack| stack.count)
        .sum()
}

/// Whether chests are calculated for a version: the tables and seeds are those of 1.21.
pub fn supported(mc_version: i32) -> bool {
    mc_version >= mc::MC_1_21_1
}

/// StructureTemplate.transform without a mirror.
fn rotate(x: i32, z: i32, rotation: usize, pivot: (i32, i32)) -> (i32, i32) {
    let (px, pz) = pivot;
    match rotation {
        1 => (px + pz - z, pz - px + x),
        2 => (2 * px - x, 2 * pz - z),
        3 => (px - pz + z, px + pz - x),
        _ => (x, z),
    }
}

/// The random of a structure in the chunk holding a block, by the structure's place in its generation step.
fn chunk_seeds(seed: i64, block: Pos, salt: i64, skip: i32) -> crate::rng::Xoroshiro {
    let mut rng = xoroshiro_feature_rng(seed, block.x & !15, block.z & !15, salt);
    rng.skip(skip);
    rng
}

const SUPPLY: (&str, &str) = ("Supply chest", "shipwreck_supply");
const MAP: (&str, &str) = ("Map chest", "shipwreck_map");
const TREASURE: (&str, &str) = ("Treasure chest", "shipwreck_treasure");

type ShipChest = ((&'static str, &'static str), i32, i32);

/// The chests of each ship template, in the order the game fills them: kind, x, z.
const SHIP_CHESTS: [&[ShipChest]; 10] = [
    &[(SUPPLY, 4, 9), (MAP, 5, 18), (TREASURE, 6, 24)], // with_mast
    &[(TREASURE, 2, 24), (MAP, 3, 17), (SUPPLY, 4, 8)], // upsidedown_full
    &[(MAP, 3, 17), (SUPPLY, 4, 8)],                    // upsidedown_fronthalf
    &[(TREASURE, 2, 12), (MAP, 3, 5)],                  // upsidedown_backhalf
    &[(TREASURE, 3, 24), (SUPPLY, 5, 8), (MAP, 6, 19)], // sideways_full
    &[(SUPPLY, 5, 8)],                                  // sideways_fronthalf
    &[(TREASURE, 3, 13), (MAP, 6, 8)],                  // sideways_backhalf
    &[(SUPPLY, 4, 8), (MAP, 5, 18), (TREASURE, 6, 24)], // rightsideup_full
    &[(SUPPLY, 4, 8)],                                  // rightsideup_fronthalf
    &[(MAP, 5, 6), (TREASURE, 6, 12)],                  // rightsideup_backhalf
];

/// The chests of the shipwreck starting at a position.
/// Nothing for a ship on a beach: the game builds those from other templates.
pub fn shipwreck_chests(seed: i64, start: Pos, mc_version: i32, overworld: &Generator) -> Vec<Chest> {
    if !cubiomes::is_oceanic(overworld.biome_at(4, (start.x >> 2) + 2, 319 >> 2, (start.z >> 2) + 2)) {
        return Vec::new();
    }
    ocean_shipwreck_chests(seed, start, mc_version, |_| true)
}

/// The same for a ship known to be in an ocean, which needs no biomes. Only the chests whose loot
/// table is wanted.
pub fn ocean_shipwreck_chests(seed: i64, start: Pos, mc_version: i32, wanted: impl Fn(&str) -> bool) -> Vec<Chest> {
    const SALT: i64 = 40017;
    let (rotation, kind) = ship_layout(seed, start);
    let placed: Vec<_> = SHIP_CHESTS[kind]
        .iter()
        .map(|&(table, x, z)| {
            let (x, z) = rotate(x, z, rotation, (4, 15));
            let pos = Pos {
                x: start.x + x,
                z: start.z + z,
            };
            (table, pos)
        })
        .collect();

    placed
        .iter()
        .filter(|((_, table), _)| wanted(table))
        .map(|&((name, table), pos)| {
            let same_chunk = |other: &Pos| (other.x >> 4, other.z >> 4) == (pos.x >> 4, pos.z >> 4);
            // In a chunk the game first gives every chest a seed, then a second one in template order.
            let chests = placed.iter().filter(|(_, other)| same_chunk(other)).count();
            let before = placed
                .iter()
                .take_while(|(_, other)| *other != pos)
                .filter(|(_, other)| same_chunk(other))
                .count();
            let loot_table_seed = chunk_seeds(seed, pos, SALT, 2 * (chests + before) as i32).next_long();
            Chest {
                name,
                pos,
                loot_table_seed,
                items: roll_named(table, loot_table_seed, mc_version),
            }
        })
        .collect()
}

/// The four chests of the desert pyramid starting at a position.
pub fn desert_pyramid_chests(seed: i64, start: Pos, mc_version: i32) -> Vec<Chest> {
    const SALT: i64 = 40001;
    // One call lowers the pyramid; then come the chests to the north, east, south and west.
    let mut rng = chunk_seeds(seed, start, SALT, 1);
    let orientation = crate::rng::carver_rng(seed, start.x >> 4, start.z >> 4).next_int(4);
    [(10, 8), (12, 10), (10, 12), (8, 10)]
        .into_iter()
        .map(|(x, z)| {
            let (x, z) = match orientation {
                0 => (x, 20 - z),
                1 => (z, x),
                2 => (x, z),
                _ => (20 - z, x),
            };
            let loot_table_seed = rng.next_long();
            Chest {
                name: "Chest",
                pos: Pos {
                    x: start.x + x,
                    z: start.z + z,
                },
                loot_table_seed,
                items: roll_named("desert_pyramid", loot_table_seed, mc_version),
            }
        })
        .collect()
}

/// Size and chest position (x, z) of the ruined portal templates portal_1..10 and giant_portal_1..3.
const PORTALS: [[i32; 4]; 10] = [
    [6, 6, 2, 0],
    [9, 9, 8, 6],
    [8, 9, 3, 6],
    [8, 9, 3, 2],
    [10, 7, 4, 2],
    [5, 7, 1, 4],
    [9, 9, 0, 2],
    [14, 9, 4, 2],
    [10, 9, 4, 0],
    [12, 10, 2, 7],
];
const GIANT_PORTALS: [[i32; 4]; 3] = [[11, 16, 4, 3], [11, 16, 9, 9], [16, 16, 9, 3]];

/// The chest of the overworld ruined portal starting at a position.
///
/// The game has a portal type per group of biomes and tries each of them here; which one stands is
/// taken from the biome at the surface. A portal buried in a cave under another biome can differ.
pub fn ruined_portal_chest(seed: i64, start: Pos, mc_version: i32, overworld: &Generator) -> Option<Chest> {
    let surface = |x: i32, z: i32| match overworld.biome_at(4, x >> 2, 80, z >> 2) {
        // A mountain biome to the game; Cubiomes does not list it as one.
        biome::CHERRY_GROVE => biome::MEADOW,
        found => found,
    };
    let mut variant = cubiomes::portal_variant(mc_version, seed, start, surface(start.x + 8, start.z + 8))?;
    let mut chest = (0, 0);

    // The type decides the template, and the template where the biome is read: settle on a pair that agrees.
    for _ in 0..3 {
        let templates: &[[i32; 4]] = if variant.giant { &GIANT_PORTALS } else { &PORTALS };
        let [size_x, size_z, x, z] = *templates.get(variant.template.checked_sub(1)?)?;
        let pivot = (size_x / 2, size_z / 2);
        let place = |x: i32, z: i32| rotate(if variant.mirror { x } else { -x }, z, variant.rotation, pivot);
        chest = place(x, z);

        let (a, b) = (place(0, 0), place(size_x - 1, size_z - 1));
        let middle = |a: i32, b: i32| a.min(b) + ((a - b).abs() + 1) / 2;
        let found = surface(start.x + middle(a.0, b.0), start.z + middle(a.1, b.1));
        let there = cubiomes::portal_variant(mc_version, seed, start, found)?;
        if there.category == variant.category {
            break;
        }
        variant = there;
    }

    // The portal types follow each other in the game's list of structures.
    let salt = 40010
        + match variant.category {
            biome::DESERT => 1,
            biome::JUNGLE => 2,
            biome::MOUNTAINS => 3,
            biome::OCEAN => 5,
            biome::SWAMP => 6,
            _ => 0,
        };
    let pos = Pos {
        x: start.x + chest.0,
        z: start.z + chest.1,
    };
    let loot_table_seed = chunk_seeds(seed, pos, salt, 0).next_long();
    Some(Chest {
        name: "Chest",
        pos,
        loot_table_seed,
        items: roll_named("ruined_portal", loot_table_seed, mc_version),
    })
}
