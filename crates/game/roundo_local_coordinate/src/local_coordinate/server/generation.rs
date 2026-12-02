//! Dedicated worker for deterministic procedural chunk generation.

use super::super::{data::Chunk, pcg::build_generated_chunk};
use super::WorldChunkGenerator;
use crate::{AtomicVoxelId, ChunkId, GeneratedChunk};
use bevy::prelude::Entity;
use roundo_infrastructure::toolbox::{
    CrossbeamThreadPipe, CrossbeamThreadPipeEndpointA, CrossbeamThreadPipeEndpointB,
};
use std::sync::Arc;

/// Immutable generation request transferred off the ECS thread.
pub(super) struct ChunkGenerationJob {
    pub id: ChunkId,
    pub owner: Entity,
    pub epoch: Arc<()>,
    pub generator: WorldChunkGenerator,
    pub installation: Option<crate::CoordinateIncarnation>,
    pub solid: AtomicVoxelId,
    pub cache_render: bool,
}

/// Generated chunk paired with its owning local coordinate.
pub(super) struct ChunkGenerationResult {
    pub id: ChunkId,
    pub owner: Entity,
    pub epoch: Arc<()>,
    pub generator: WorldChunkGenerator,
    pub chunk: GeneratedChunk,
    pub stored: Chunk,
    pub installation: Option<crate::CoordinateIncarnation>,
    pub solid: AtomicVoxelId,
}

#[derive(Clone)]
/// Non-blocking ECS-side endpoint for the generation thread.
pub(super) struct ChunkGenerationWorker {
    pipe: CrossbeamThreadPipeEndpointA<ChunkGenerationJob, ChunkGenerationResult>,
}

impl ChunkGenerationWorker {
    pub fn spawn(name: &str) -> Self {
        let pipe = CrossbeamThreadPipe::new();
        let worker_pipe = pipe.endpoint_b();
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run_worker(worker_pipe))
            .expect("world PCG worker thread must start");
        Self {
            pipe: pipe.endpoint_a(),
        }
    }

    pub fn submit(&self, job: ChunkGenerationJob) -> Result<(), ChunkGenerationJob> {
        self.pipe.try_send(job)
    }

    pub fn try_receive(&self) -> Option<ChunkGenerationResult> {
        self.pipe.try_receive()
    }
}

// Channel closure terminates the worker when its World is dropped.
fn run_worker(pipe: CrossbeamThreadPipeEndpointB<ChunkGenerationJob, ChunkGenerationResult>) {
    while let Some(job) = pipe.receive() {
        let chunk = job.generator.generate_chunk(job.id.coordinate);
        let stored = build_generated_chunk(&chunk, job.solid, job.cache_render);
        if pipe
            .try_send(ChunkGenerationResult {
                id: job.id,
                owner: job.owner,
                epoch: job.epoch,
                generator: job.generator,
                chunk,
                stored,
                installation: job.installation,
                solid: job.solid,
            })
            .is_err()
        {
            break;
        }
        std::thread::yield_now();
    }
}
