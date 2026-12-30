use crate::cubiomes::{is_deep_ocean, Generator, Strongholds};
use crate::filter::{get_bit, SeedInfo};

// Signs for x/z in each quadrant: 0 = pos/pos, 1 = neg/pos, 2 = pos/neg, 3 = neg/neg.
const X_MULT: [i64; 4] = [1, -1, 1, -1];
const Z_MULT: [i64; 4] = [1, 1, -1, -1];

fn dist_sq(x1: i64, z1: i64, x2: i64, z2: i64) -> i64 {
    (x1 - x2) * (x1 - x2) + (z1 - z2) * (z1 - z2)
}

/// Bit set of the quadrants holding a wanted fortress; pos/pos when fortress filtering is off.
fn fortress_quadrants(info: &SeedInfo) -> i32 {
    let mut quadrants = 0;
    for fort in info.fortresses.as_slice() {
        let quadrant = (fort.x < 0) as i32 + 2 * (fort.z < 0) as i32;
        quadrants |= 1 << quadrant;
    }
    if quadrants == 0 {
        1
    } else {
        quadrants
    }
}

/// Structure-seed check that the first stronghold is roughly at an FSG blind position.
pub fn fsg_stronghold_angle(lower48: i64, info: &SeedInfo, max_dist: i32, mc_version: i32) -> bool {
    let quadrants = fortress_quadrants(info);
    let sh = Strongholds::new(mc_version, lower48).first_approx;
    let (x, z) = (sh.x as i64, sh.z as i64);
    let limit = max_dist.wrapping_mul(max_dist) as i64;

    (0..4).filter(|&i| get_bit(quadrants, i as i32)).any(|i| {
        dist_sq(x, z, X_MULT[i] * 1200, Z_MULT[i] * 1200) <= limit
            || dist_sq(x, z, -X_MULT[i] * 1639, Z_MULT[i] * 439) <= limit
            || dist_sq(x, z, X_MULT[i] * 439, -Z_MULT[i] * 1639) <= limit
    })
}

/// Requires one of the first three strongholds within max_dist of the FSG blind coordinates.
pub fn fsg_stronghold_pos(
    seed: i64,
    info: &SeedInfo,
    max_dist: i32,
    ocean_check: bool,
    mc_version: i32,
    overworld: &Generator,
) -> bool {
    let quadrants = fortress_quadrants(info);
    let mut strongholds = Strongholds::new(mc_version, seed);

    let mut best_dist: i64 = 0xFFFFFF;
    let mut best = None;

    for _ in 0..3 {
        let Some(pos) = strongholds.next(overworld) else { break };
        for i in (0..4).filter(|&i| get_bit(quadrants, i as i32)) {
            let dist = dist_sq(pos.x as i64, pos.z as i64, X_MULT[i] * 1200, Z_MULT[i] * 1200) as i32 as i64;
            if dist < best_dist {
                best_dist = dist;
                best = Some(pos);
            }
        }
    }

    if best_dist > max_dist.wrapping_mul(max_dist) as i64 {
        return false;
    }
    let Some(best) = best else { return false };

    // The biome is only checked for the closest candidate; biome checks are slow.
    !ocean_check || is_deep_ocean(overworld.biome_at(1, best.x, 63, best.z))
}

/// Requires one of the first three strongholds within max_dist blocks of the origin.
pub fn close_stronghold_pos(
    seed: i64,
    max_dist: i32,
    ocean_check: bool,
    mc_version: i32,
    overworld: &Generator,
) -> bool {
    let mut strongholds = Strongholds::new(mc_version, seed);

    for _ in 0..3 {
        let Some(pos) = strongholds.next(overworld) else { break };
        let dist = pos.x.wrapping_mul(pos.x).wrapping_add(pos.z.wrapping_mul(pos.z));
        if dist <= max_dist.wrapping_mul(max_dist) {
            return !ocean_check || is_deep_ocean(overworld.biome_at(1, pos.x, 63, pos.z));
        }
    }

    false
}
