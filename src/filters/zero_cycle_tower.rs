use crate::rng::{shuffle, JavaRng};

/// Checks the dragon's perch direction and the tower used for a zero cycle.
pub fn zero_cycle_towers(seed: i64, zero_direction: i32, zero_towers: i32) -> bool {
    let mut towers = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];

    let pillar_seed = JavaRng::new(seed).next_long() & 0xFFFF;
    shuffle(&mut JavaRng::new(pillar_seed), &mut towers);

    let front = towers[0] > towers[5];

    if front && zero_direction / 2 == 0 {
        return false;
    }
    if !front && zero_direction % 2 == 0 {
        return false;
    }

    let tower_index = if front { towers[9] } else { towers[4] };

    (zero_towers >> (9 - tower_index)) & 1 != 0
}
