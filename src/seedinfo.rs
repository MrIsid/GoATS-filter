//! Writer for data/seedinfo.txt, in the format config.py and the lava checker read.

use std::io::{self, Write};

use crate::cubiomes::Pos;
use crate::filter::{Filter, SeedInfo};

fn section(out: &mut impl Write, name: &str, positions: &[Pos]) -> io::Result<()> {
    if positions.is_empty() {
        return Ok(());
    }
    writeln!(out, "{name}")?;
    for pos in positions {
        writeln!(out, "{} {}", pos.x, pos.z)?;
    }
    Ok(())
}

pub fn write_seed_info(out: &mut impl Write, seed: i64, info: &SeedInfo, filter: &Filter) -> io::Result<()> {
    writeln!(out, "SEED\n{seed}")?;

    if filter.spawn_point {
        writeln!(out, "SPAWN\n{} {}", info.spawn_point.x, info.spawn_point.z)?;
    }

    section(out, "BT", info.buried_treasures.as_slice())?;
    section(out, "SHIP", info.shipwrecks.as_slice())?;
    section(out, "RUINED_PORTAL", info.ruined_portal.as_slice())?;
    section(out, "VILLAGE", info.villages.as_slice())?;
    section(out, "JUNGLE_TEMPLE", info.jungle_temples.as_slice())?;
    section(out, "DESERT_TEMPLE", info.desert_temples.as_slice())?;
    section(out, "MAGMA_RAVINE_START", info.magma_ravines.as_slice())?;
    section(out, "LAVA_POOL", info.lava_pools.as_slice())?;
    section(out, "BASTION", info.bastions.as_slice())?;
    section(out, "FORTRESS", info.fortresses.as_slice())?;

    writeln!(out)
}
