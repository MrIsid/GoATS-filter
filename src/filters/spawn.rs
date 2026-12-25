use crate::cubiomes::Generator;
use crate::filter::SeedInfo;

/// Requires the world spawn to be within "range" blocks of the origin on both axes.
pub fn spawn_pos(info: &mut SeedInfo, range: i32, accurate: bool, overworld: &Generator) -> bool {
    let spawn = if accurate {
        overworld.spawn()
    } else {
        overworld.estimate_spawn()
    };
    if spawn.x > range || spawn.x < -range || spawn.z > range || spawn.z < -range {
        return false;
    }
    info.spawn_point = spawn;
    true
}
