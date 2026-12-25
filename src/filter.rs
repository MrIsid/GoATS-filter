//! The filter configuration (parsed from the code that config.py writes to data/filter.txt)
//! and the per-seed record of what the filters found.

use crate::cubiomes::{mc, Pos};

/// Fixed-capacity list, mirroring the bounded arrays of the original SeedInfo.
#[derive(Clone, Copy, Debug)]
pub struct List<T: Copy + Default, const N: usize> {
    items: [T; N],
    len: usize,
}

impl<T: Copy + Default, const N: usize> Default for List<T, N> {
    fn default() -> Self {
        List {
            items: [T::default(); N],
            len: 0,
        }
    }
}

impl<T: Copy + Default, const N: usize> List<T, N> {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn is_full(&self) -> bool {
        self.len == N
    }

    /// Appends an item; silently drops it when the list is full.
    pub fn push(&mut self, item: T) {
        if self.len < N {
            self.items[self.len] = item;
            self.len += 1;
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn as_slice(&self) -> &[T] {
        &self.items[..self.len]
    }

    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.items[..self.len]
    }

    /// Keeps the items the predicate accepts, in order. Returns whether any are left.
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) -> bool {
        let mut kept = 0;
        for i in 0..self.len {
            if keep(&self.items[i]) {
                self.items[kept] = self.items[i];
                kept += 1;
            }
        }
        self.len = kept;
        kept > 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BtLoot {
    pub iron: i32,
    pub gold: i32,
    pub tnt: i32,
    pub emerald: i32,
    pub diamond: i32,
    pub food: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SeedInfo {
    pub fortresses: List<Pos, 4>,
    pub bastions: List<Pos, 4>,
    pub villages: List<Pos, 4>,
    pub jungle_temples: List<Pos, 4>,
    pub ruined_portal: Option<Pos>,
    pub buried_treasures: List<Pos, 8>,
    pub lava_pools: List<Pos, 10>,
    pub shipwrecks: List<Pos, 4>,
    pub magma_ravines: List<Pos, 5>,
    pub desert_temples: List<Pos, 4>,
    pub spawn_point: Pos,
    /// Loot of the first buried treasure that met the requirements.
    pub bt_loot: BtLoot,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RpLootRequirements {
    pub iron: i32,
    pub gold: i32,
    pub light: i32,
    pub obby: i32,
    pub looting: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ShipLootRequirements {
    pub iron: i32,
    pub gold: i32,
    pub emerald: i32,
    pub diamond: i32,
    pub carrot: i32,
    pub wheat: i32,
    pub tnt: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DtLootRequirements {
    pub iron: i32,
    pub gold: i32,
    pub diamond: i32,
    pub emerald: i32,
    pub gunpowder: i32,
    pub god_apple: i32,
}

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub mc_version: i32,
    pub seed_requirement: u64,
    pub output_seed_info: bool,

    pub bastion: bool,
    pub bast_range: i32,
    pub bast_types: i32,
    pub bast_quadrants: i32,

    pub fortress: bool,
    pub fort_range: i32,
    pub double_spawner: bool,
    pub fort_quadrants: i32,

    pub stronghold: bool,
    pub fsg_stronghold: bool,
    pub sh_range_from_ref: i32,
    pub check_sh_ocean: bool,

    pub village: bool,
    pub village_range: i32,
    pub village_biome_code: i32,
    pub village_quadrants: i32,

    pub ruined_portal: bool,
    pub rp_range: i32,
    pub lava_portal: bool,
    pub check_rp_loot: bool,
    pub rp_loot: RpLootRequirements,

    pub lava_pool: bool,
    pub lava_range: i32,
    pub pool_minimum: i32,

    pub buried_treasure: bool,
    pub bt_range: i32,
    pub bt_exclude_range: i32,
    pub bt_minimum: i32,
    pub bt_maximum: i32,
    pub check_bt_loot: bool,
    pub bt_loot: BtLoot,
    pub bt_quadrants: i32,

    pub spawn_point: bool,
    pub sp_range: i32,
    pub sp_accuracy: bool,

    pub end_towers: bool,
    pub zero_direction: i32,
    pub zero_towers: i32,

    pub end_cage: bool,
    pub cage_limit: i32,

    pub shipwreck: bool,
    pub ship_range: i32,
    pub ship_types: i32,
    pub check_ship_loot: bool,
    pub ship_loot: ShipLootRequirements,
    pub ship_quadrants: i32,

    pub magma_ravine: bool,
    pub ravine_range: i32,
    pub ravine_quadrants: i32,

    pub jungle_temple: bool,
    pub jt_range: i32,
    pub jt_quadrants: i32,

    pub desert_temple: bool,
    pub dt_range: i32,
    pub check_dt_loot: bool,
    pub dt_loot: DtLootRequirements,
    pub dt_quadrants: i32,
}

/// Cubiomes version for each minor version number used in filter codes (1.0 to 1.21).
#[rustfmt::skip]
const SUPPORTED_VERSIONS: [i32; 22] = [
    mc::MC_1_0, 4, 5, mc::MC_1_3, 7, 8, 9, 10, 11, mc::MC_1_9,
    13, 14, 15, mc::MC_1_13, 17, 18, mc::MC_1_16, mc::MC_1_17, mc::MC_1_18, mc::MC_1_19,
    mc::MC_1_20, mc::MC_1_21,
];

impl Filter {
    /// Parses a filter code: whitespace-separated integers, read in the same order as the C parser.
    /// Missing trailing values count as 0, as they did with strtol.
    pub fn parse(code: &str) -> Result<Filter, String> {
        let mut tokens = code.split_whitespace();
        let mut next = || -> Result<i64, String> {
            match tokens.next() {
                None => Ok(0),
                Some(token) => token.parse::<i64>().map_err(|_| format!("'{token}' is not a number")),
            }
        };
        macro_rules! int {
            () => {
                next()? as i32
            };
        }
        macro_rules! flag {
            () => {
                next()? != 0
            };
        }

        let mut f = Filter::default();

        let version = next()?;
        f.mc_version = *usize::try_from(version)
            .ok()
            .and_then(|v| SUPPORTED_VERSIONS.get(v))
            .ok_or_else(|| format!("unsupported Minecraft version 1.{version}"))?;

        let seed_requirement = next()?;
        f.seed_requirement = if seed_requirement < 0 {
            u64::MAX - 1
        } else {
            seed_requirement as u64
        };
        f.output_seed_info = flag!();

        f.bastion = flag!();
        if f.bastion {
            f.bast_range = int!();
            f.bast_types = int!();
            f.bast_quadrants = int!();
        }

        f.fortress = flag!();
        if f.fortress {
            f.fort_range = int!();
            f.double_spawner = flag!();
            f.fort_quadrants = int!();
        }

        f.stronghold = flag!();
        if f.stronghold {
            f.fsg_stronghold = flag!();
            f.sh_range_from_ref = int!();
            f.check_sh_ocean = flag!();
        }

        f.village = flag!();
        if f.village {
            f.village_range = int!();
            f.village_biome_code = int!();
            f.village_quadrants = int!();
        }

        f.ruined_portal = flag!();
        if f.ruined_portal {
            f.rp_range = int!();
            f.lava_portal = flag!();
            f.rp_loot = RpLootRequirements {
                iron: int!(),
                gold: int!(),
                light: int!(),
                obby: int!(),
                looting: int!(),
            };
            let l = f.rp_loot;
            f.check_rp_loot = l.iron != 0 || l.gold != 0 || l.light != 0 || l.obby != 0 || l.looting != 0;
        }

        f.lava_pool = flag!();
        if f.lava_pool {
            f.lava_range = int!();
            f.pool_minimum = int!();
        }

        f.buried_treasure = flag!();
        if f.buried_treasure {
            f.bt_range = int!();
            f.bt_exclude_range = int!();
            f.bt_minimum = int!();
            f.bt_maximum = int!();
            f.bt_loot = BtLoot {
                iron: int!(),
                gold: int!(),
                tnt: int!(),
                emerald: int!(),
                diamond: int!(),
                food: int!(),
            };
            let l = f.bt_loot;
            f.check_bt_loot =
                l.iron != 0 || l.gold != 0 || l.tnt != 0 || l.emerald != 0 || l.diamond != 0 || l.food != 0;
            f.bt_quadrants = int!();
        }

        f.spawn_point = flag!();
        if f.spawn_point {
            f.sp_range = int!();
            f.sp_accuracy = flag!();
        }

        f.end_towers = flag!();
        if f.end_towers {
            f.zero_direction = int!();
            f.zero_towers = int!();
        }

        f.shipwreck = flag!();
        if f.shipwreck {
            f.ship_range = int!();
            f.ship_types = int!();
            f.ship_loot = ShipLootRequirements {
                iron: int!(),
                gold: int!(),
                emerald: int!(),
                diamond: int!(),
                carrot: int!(),
                wheat: int!(),
                tnt: int!(),
            };
            let l = f.ship_loot;
            let requires_front = l.carrot != 0 || l.wheat != 0 || l.tnt != 0;
            let requires_back = l.iron != 0 || l.gold != 0 || l.emerald != 0 || l.diamond != 0;

            // A loot requirement on one half rules out ships that only have the other half.
            if requires_front {
                f.ship_types &= !(1 << 1);
            }
            if requires_back {
                f.ship_types &= !(1 << 2);
            }
            f.check_ship_loot = requires_front || requires_back;
            f.ship_quadrants = int!();
        }

        f.magma_ravine = flag!();
        if f.magma_ravine {
            f.ravine_range = int!();
            f.ravine_quadrants = int!();
        }

        f.jungle_temple = flag!();
        if f.jungle_temple {
            f.jt_range = int!();
            f.jt_quadrants = int!();
        }

        f.desert_temple = flag!();
        if f.desert_temple {
            f.dt_range = int!();
            f.dt_loot = DtLootRequirements {
                iron: int!(),
                gold: int!(),
                diamond: int!(),
                emerald: int!(),
                gunpowder: int!(),
                god_apple: int!(),
            };
            let l = f.dt_loot;
            f.check_dt_loot =
                l.iron != 0 || l.gold != 0 || l.diamond != 0 || l.emerald != 0 || l.gunpowder != 0 || l.god_apple != 0;
            f.dt_quadrants = int!();
        }

        f.end_cage = flag!();
        if f.end_cage {
            f.cage_limit = int!();
        }

        // Structures that do not exist in the selected version are switched off.
        f.bastion &= f.mc_version >= mc::MC_1_16;
        f.ruined_portal &= f.mc_version >= mc::MC_1_16;
        f.shipwreck &= f.mc_version >= mc::MC_1_13;
        f.buried_treasure &= f.mc_version >= mc::MC_1_13;
        f.magma_ravine &= f.mc_version >= mc::MC_1_13;
        f.end_towers &= f.mc_version >= mc::MC_1_9;
        f.jungle_temple &= f.mc_version >= mc::MC_1_3;
        f.desert_temple &= f.mc_version >= mc::MC_1_3;

        Ok(f)
    }
}

/// Whether the given bit of a quadrant code is set.
pub fn get_bit(n: i32, bit: i32) -> bool {
    (n >> bit) & 1 != 0
}

/// Whether a block position lies within "range" chunks of the origin on both axes.
pub fn within_chunks(pos: Pos, range: i32) -> bool {
    pos.x <= range * 16 && pos.x >= -range * 16 && pos.z <= range * 16 && pos.z >= -range * 16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_shipped_example_code() {
        let f = Filter::parse("20 10 1 0 0 0 0 0 0 1 1 1 1 1 25 0 0 0 6 6 15 0 0 0 0 0 0 0").unwrap();
        assert_eq!(f.mc_version, mc::MC_1_20);
        assert_eq!(f.seed_requirement, 10);
        assert!(f.output_seed_info && f.buried_treasure && f.check_bt_loot);
        assert_eq!(
            (f.bt_range, f.bt_exclude_range, f.bt_minimum, f.bt_maximum),
            (1, 1, 1, 1)
        );
        assert_eq!(
            f.bt_loot,
            BtLoot {
                iron: 25,
                gold: 0,
                tnt: 0,
                emerald: 0,
                diamond: 6,
                food: 6
            }
        );
        assert_eq!(f.bt_quadrants, 15);
        assert!(!f.shipwreck && !f.end_cage);
    }

    #[test]
    fn rejects_unknown_versions() {
        assert_eq!(Filter::parse("21 1 0").unwrap().mc_version, mc::MC_1_21);
        assert!(Filter::parse("22 1 0").is_err());
        assert!(Filter::parse("abc").is_err());
    }
}
