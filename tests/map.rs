//! The biome map must agree with the single-position biome lookup the filters use.

use goats::cubiomes::{biome_colors, biome_name, mc, Generator};

#[test]
fn map_cells_match_single_lookups() {
    for (version, nether) in [
        (mc::MC_1_21, false),
        (mc::MC_1_21, true),
        (mc::MC_1_16, false),
        (mc::MC_1_9, false),
    ] {
        let mut generator = Generator::new(version);
        if nether {
            generator.apply_nether(2712756397743866543);
        } else {
            generator.apply_overworld(2712756397743866543);
        }
        let (corner, side) = (-32, 64);
        let map = generator.biomes(4, corner, corner, side, side).unwrap();
        assert_eq!(map.len(), side * side);
        for (i, &id) in map.iter().enumerate().step_by(37) {
            let (x, z) = (corner + (i % side) as i32, corner + (i / side) as i32);
            assert_eq!(
                id,
                generator.biome_at(4, x, 15, z),
                "version {version} at cell {x}, {z}"
            );
            assert!(biome_name(version, id).is_some());
            assert_ne!(biome_colors()[id as usize], [0, 0, 0]);
        }
    }
}
