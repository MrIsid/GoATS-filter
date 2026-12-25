use crate::cubiomes::surface_height_end;

/// Limits how tall the obsidian cage around the End spawn platform can be.
pub fn end_cage(lower48: i64, mc_version: i32, end_cage_limit: i32) -> bool {
    surface_height_end(mc_version, lower48, 100, 0) <= 51 + end_cage_limit
}
