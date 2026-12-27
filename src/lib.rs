//! GoATS: a configurable Minecraft seed finder. Rust port of the original C program,
//! using the Cubiomes C library for biome and structure generation.

pub mod cubiomes;
pub mod estimate;
pub mod filter;
pub mod filters;
pub mod logic;
pub mod loot;
pub mod odds;
pub mod priority;
pub mod rng;
pub mod search;
pub mod seedinfo;
