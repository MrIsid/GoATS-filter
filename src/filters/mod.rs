//! One module per filter. Functions taking "lower48" depend only on the structure seed;
//! functions taking "seed" need the full 64-bit world seed.

pub mod bastion;
pub mod buried_treasure;
pub mod desert_temple;
pub mod end_island;
pub mod fortress;
pub mod jungle_temple;
pub mod lava_pool;
pub mod magma_ravine;
pub mod ruined_portal;
pub mod shipwreck;
pub mod spawn;
pub mod stronghold;
pub mod village;
pub mod zero_cycle_tower;

use crate::cubiomes::{structure_pos, Pos};
use crate::filter::{get_bit, within_chunks};

/// Calls "found" for the structure of each allowed quadrant region that lies within range.
fn scan_quadrants(
    structure: i32,
    mc_version: i32,
    lower48: i64,
    range: i32,
    quadrants: i32,
    mut found: impl FnMut(Pos),
) {
    let mut quadrant = -1;
    for reg_x in -1..=0 {
        for reg_z in -1..=0 {
            quadrant += 1;
            if !get_bit(quadrants, quadrant) {
                continue;
            }
            if let Some(pos) = structure_pos(structure, mc_version, lower48, reg_x, reg_z) {
                if within_chunks(pos, range) {
                    found(pos);
                }
            }
        }
    }
}

/// Calls "visit" for every chunk of the allowed quadrants, each quadrant being "range" chunks wide.
fn scan_chunks(range: i32, quadrants: i32, mut visit: impl FnMut(i32, i32)) {
    let mut quadrant = -1;
    for reg_x in -1..=0 {
        for reg_z in -1..=0 {
            quadrant += 1;
            if !get_bit(quadrants, quadrant) {
                continue;
            }
            for cx in 0..range {
                for cz in 0..range {
                    visit(cx + reg_x * range, cz + reg_z * range);
                }
            }
        }
    }
}
