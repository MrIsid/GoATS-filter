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

/// The structure list of an area must agree with asking Cubiomes region by region.
#[test]
fn area_structures_match_single_lookups() {
    use goats::cubiomes::{structure, structure_pos};
    let seed = 2712756397743866543;
    for version in [mc::MC_1_21, mc::MC_1_16] {
        let mut generator = Generator::new(version);
        generator.apply_overworld(seed);
        let (from, to) = (-2048, 2048);
        let types = [structure::VILLAGE, structure::TREASURE];
        let list = generator.structures(from, from, to, to, &types);
        for (kind, region_chunks) in [(structure::VILLAGE, 32), (structure::TREASURE, 1)] {
            let size = region_chunks * 16;
            let mut expected = Vec::new();
            for rz in from.div_euclid(size)..=(to - 1).div_euclid(size) {
                for rx in from.div_euclid(size)..=(to - 1).div_euclid(size) {
                    let Some(pos) = structure_pos(kind, version, seed, rx, rz) else {
                        continue;
                    };
                    let inside = (from..to).contains(&pos.x) && (from..to).contains(&pos.z);
                    if inside && generator.viable_structure_pos(kind, pos) != 0 {
                        expected.push((pos.x, pos.z));
                    }
                }
            }
            let mut got: Vec<_> = list.iter().filter(|s| s.kind == kind).map(|s| (s.x, s.z)).collect();
            got.sort();
            expected.sort();
            assert!(!expected.is_empty(), "version {version}, structure {kind}");
            assert_eq!(got, expected, "version {version}, structure {kind}");
        }
    }
    // In the nether of 1.18+, a fortress and a bastion never share a place.
    let mut generator = Generator::new(mc::MC_1_21);
    generator.apply_nether(seed);
    let list = generator.structures(-4096, -4096, 4096, 4096, &[structure::FORTRESS, structure::BASTION]);
    let places = |kind| list.iter().filter(move |s| s.kind == kind).map(|s| (s.x, s.z));
    assert!(places(structure::FORTRESS).count() > 0 && places(structure::BASTION).count() > 0);
    for fortress in places(structure::FORTRESS) {
        assert!(places(structure::BASTION).all(|bastion| bastion != fortress));
    }
}

/// Before 1.16 the nether is one biome, and its fortresses can still be listed.
#[test]
fn old_nether_has_fortresses() {
    use goats::cubiomes::structure;
    for version in [mc::MC_1_9, mc::MC_1_13, mc::MC_1_15] {
        let mut generator = Generator::new(version);
        generator.apply_nether(123);
        assert!(generator
            .biomes(4, 0, 0, 8, 8)
            .is_some_and(|biomes| biomes.iter().all(|&id| id == 8)));
        assert!(!generator
            .structures(-2048, -2048, 2048, 2048, &[structure::FORTRESS])
            .is_empty());
    }
}
