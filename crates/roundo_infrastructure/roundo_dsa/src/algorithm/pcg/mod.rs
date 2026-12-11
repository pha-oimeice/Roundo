//! Procedural generation algorithms independent of ECS and storage crates.
pub mod bubble_layout;
pub mod chunk_generator;
pub mod floating_islands;
pub mod infinite_spheres;
pub mod maze;
mod spatial_seed;
pub mod superflat;

pub use chunk_generator::{
    CHUNK_EDGE_LENGTH, ChunkCoordinate, ChunkGenerator, EMPTY_MATERIAL_ID, GeneratedChunk,
    SOLID_MATERIAL_ID,
};
