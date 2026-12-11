//! Deterministic seed mixing for procedural spatial cells.

pub(super) fn hash_cell(seed: u64, coordinate: [i64; 3]) -> u64 {
    coordinate
        .into_iter()
        .enumerate()
        .fold(seed ^ 0xa076_1d64_78bd_642f, |hash, (axis, value)| {
            mix64(hash ^ (value as u64).wrapping_mul(COORDINATE_SALTS[axis]))
        })
}

const COORDINATE_SALTS: [u64; 3] = [
    0xe703_7ed1_a0b4_28db,
    0x8ebc_6af0_9c88_c6e3,
    0x5899_65cc_7537_4cc3,
];

pub(super) fn mix64(mut value: u64) -> u64 {
    value ^= value >> 32;
    value = value.wrapping_mul(0xd6e8_feb8_6659_fd93);
    value ^= value >> 32;
    value = value.wrapping_mul(0xd6e8_feb8_6659_fd93);
    value ^ (value >> 32)
}
