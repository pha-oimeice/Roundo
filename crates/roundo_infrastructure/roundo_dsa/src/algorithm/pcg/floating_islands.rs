//! Debug terrain for inspecting a bubble layout without coupling placement to terrain.

use super::{
    CHUNK_EDGE_LENGTH, ChunkCoordinate, EMPTY_MATERIAL_ID, GeneratedChunk, SOLID_MATERIAL_ID,
    bubble_layout::{Bubble, BubbleLayout},
    chunk_generator::voxel_index,
};

/// Composes the layout and island stages into a pure `(chunk_position, seed) -> chunk`.
/// Space outside the layout's whole-chunk claims is always air.
pub fn floating_islands(layout: BubbleLayout) -> impl Fn(ChunkCoordinate, u64) -> GeneratedChunk {
    move |position, seed| {
        layout
            .bubble_at(position, seed)
            .map_or_else(GeneratedChunk::default, |bubble| {
                bubble_to_island_chunk(bubble, position)
            })
    }
}

/// Samples a flat-topped island that tapers downward, only in an owned chunk.
fn bubble_to_island_chunk(bubble: Bubble, position: ChunkCoordinate) -> GeneratedChunk {
    let edge = CHUNK_EDGE_LENGTH as i128;
    // Doubled voxel units represent voxel centers exactly.
    let [x0, y0, z0] = std::array::from_fn(|axis| {
        (i128::from(position[axis]) - bubble.center_in_chunks[axis]) * 2 * edge + 1
    });
    let top_radius = i128::from(bubble.radius_in_chunks) * edge * 3 / 2;
    let mut voxels = None;
    for y in 0..CHUNK_EDGE_LENGTH {
        let height = y0 + 2 * y as i128;
        let radius = top_radius + height;
        if height >= 0 || radius <= 0 {
            continue;
        }
        for z in 0..CHUNK_EDGE_LENGTH {
            let z_center = z0 + 2 * z as i128;
            let x_limit_squared = radius * radius - z_center * z_center;
            if x_limit_squared < 0 {
                continue;
            }
            for x in 0..CHUNK_EDGE_LENGTH {
                let x_center = x0 + 2 * x as i128;
                if x_center * x_center <= x_limit_squared {
                    let voxels = voxels
                        .get_or_insert_with(|| vec![EMPTY_MATERIAL_ID; CHUNK_EDGE_LENGTH.pow(3)]);
                    voxels[voxel_index([x, y, z])] = SOLID_MATERIAL_ID;
                }
            }
        }
    }

    voxels.map_or_else(GeneratedChunk::default, |voxels| {
        GeneratedChunk::from_voxels(voxels).expect("the island stage emits one complete chunk")
    })
}
