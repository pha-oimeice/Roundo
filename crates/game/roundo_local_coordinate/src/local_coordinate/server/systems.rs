//! Bounded local PCG work shared by render and collider interests.
use super::*;
use crate::{AtomicVoxelRegistry, SOLID_MATERIAL_ID, local_coordinate::RenderChunkCache};
use bevy::{
    prelude::{Insert, On},
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use generation::ChunkGenerationResult;
use std::ops::RangeInclusive;

impl Plugin for LocalCoordinateServerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((LocalCoordinateBasePlugin, LocalCoordinatePhysicsPlugin))
            .init_resource::<crate::VirtualChunkEnvironmentMap>()
            .insert_resource(GeneratedLocalCoordinates(
                self.generated_coordinates.clone(),
            ))
            .init_resource::<LocalCoordinateServerWorld>()
            .add_observer(invalidate_installed_coordinate)
            .configure_sets(
                Update,
                (
                    LocalCoordinateServerSet::Prepare,
                    LocalCoordinateSet::RebuildIndex,
                    LocalCoordinateServerSet::Commit,
                )
                    .chain(),
            )
            .add_systems(Startup, spawn_generated_local_coordinates)
            .add_systems(
                Update,
                (prepare_generated_chunks, commit_generated_chunks)
                    .chain()
                    .in_set(LocalCoordinateServerSet::Prepare),
            )
            .add_systems(
                Update,
                super::super::base::clear_chunk_changes.in_set(LocalCoordinateServerSet::Commit),
            );
    }
}

#[derive(Resource)]
struct GeneratedLocalCoordinates(Vec<PcgLocalCoordinate>);

#[derive(Default)]
pub(super) struct GenerationPlan {
    epoch: Arc<()>,
    physics: HashSet<ChunkCoordinate>,
    view: Option<PcgRenderView>,
    nonempty: Option<[RangeInclusive<i64>; 3]>,
    planned_view: Option<PcgRenderView>,
    render_plan: Option<Task<VecDeque<ChunkCoordinate>>>,
    pending_physics: VecDeque<ChunkCoordinate>,
    pending_render: VecDeque<ChunkCoordinate>,
    residents: VecDeque<ChunkCoordinate>,
}

impl GenerationPlan {
    fn reconcile(
        &mut self,
        physics: HashSet<ChunkCoordinate>,
        view: Option<PcgRenderView>,
        generator: &dyn ChunkGenerator,
    ) {
        if self.physics != physics {
            let mut pending = physics.iter().copied().collect::<Vec<_>>();
            pending.sort_unstable();
            self.physics = physics;
            self.pending_physics = pending.into();
        }
        if self.view != view {
            self.view = view;
            self.nonempty = view.map(|_| generator.potentially_nonempty_chunks());
        }
        if let Some(positions) = self.render_plan.as_mut().and_then(check_ready) {
            self.render_plan = None;
            self.pending_render = positions;
        }
        if self.render_plan.is_none() && self.planned_view != view {
            self.planned_view = view;
            if let Some((view, bounds)) = view.zip(self.nonempty.clone()) {
                self.render_plan = Some(AsyncComputeTaskPool::get().spawn(async move {
                    let mut positions = view.positions(bounds).collect::<Vec<_>>();
                    positions.sort_unstable_by(|&a, &b| {
                        view.distance_squared(a)
                            .total_cmp(&view.distance_squared(b))
                            .then(a.cmp(&b))
                    });
                    positions.into()
                }));
            } else {
                self.pending_render.clear();
            }
        }
    }

    fn wants(&self, position: ChunkCoordinate) -> bool {
        self.physics.contains(&position)
            || wants_render(self.view, self.nonempty.as_ref(), position)
    }

    fn retry(&mut self, position: ChunkCoordinate) {
        if self.physics.contains(&position) {
            self.pending_physics.push_front(position);
        } else {
            self.pending_render.push_front(position);
        }
    }
}

fn wants_render(
    view: Option<PcgRenderView>,
    nonempty: Option<&[RangeInclusive<i64>; 3]>,
    position: ChunkCoordinate,
) -> bool {
    view.zip(nonempty).is_some_and(|(view, bounds)| {
        (0..3).all(|axis| bounds[axis].contains(&position[axis])) && view.contains(position)
    })
}

fn invalidate_installed_coordinate(
    event: On<Insert<LocalCoordinate>>,
    coordinates: Query<&PcgLocalCoordinate>,
    mut world: ResMut<LocalCoordinateServerWorld>,
) {
    if let Ok(generated) = coordinates.get(event.entity) {
        world.loaded_chunks.remove(&generated.id);
        world.generation_plans.remove(&generated.id);
    }
}

// Creates one static authoritative coordinate root per configured generator.
fn spawn_generated_local_coordinates(
    mut commands: Commands,
    coordinates: Res<GeneratedLocalCoordinates>,
) {
    for coordinate in &coordinates.0 {
        commands.spawn(coordinate.clone().into_static_bundle());
    }
}

fn prepare_generated_chunks(
    mut world: ResMut<LocalCoordinateServerWorld>,
    mut physics_interests: ResMut<LocalCoordinatePhysicsInterests>,
    demands: Option<Res<super::super::world_interaction::Runtime>>,
    voxels: Res<AtomicVoxelRegistry>,
    render_cache: Option<Res<RenderChunkCache>>,
    mut coordinates: Query<(
        Entity,
        &PcgLocalCoordinate,
        &mut LocalCoordinate,
        Option<&LocalCoordinateIdentity>,
        Option<&PcgRenderView>,
    )>,
) {
    let mut active = HashSet::new();
    let mut desired_physics = HashMap::new();
    let mut physics_budget = world.physics_generation.admission();
    if let Some(demands) = demands.as_ref() {
        physics_budget = physics_budget.min(demands.physics_budget().generate_per_tick());
    }
    let mut render_budget = world.render_generation.admission();
    let solid = voxels.generated_voxel(SOLID_MATERIAL_ID);
    let cache_render = render_cache.is_some();
    for (entity, generated, mut coordinate, identity, view) in &mut coordinates {
        active.insert(generated.id);
        let requested = demands
            .as_ref()
            .map(|runtime| runtime.regions(entity, &coordinate, identity))
            .unwrap_or_default()
            .into_iter()
            .flat_map(crate::PhysicsDemandRegion::positions)
            .collect::<HashSet<_>>();
        let physics = requested
            .iter()
            .map(|position| position.to_array().map(i64::from))
            .collect::<HashSet<_>>();
        desired_physics.insert(generated.id, requested);
        let view = view.map(|view| match identity {
            Some(identity) if identity.0 == generated.id => {
                view.for_installation(&coordinate, identity.0)
            }
            _ => PcgRenderView::default(),
        });
        let LocalCoordinateServerWorld {
            loaded_chunks,
            generation_plans,
            physics_generation,
            render_generation,
        } = &mut *world;
        let loaded = loaded_chunks.entry(generated.id).or_default();
        let plan = generation_plans.entry(generated.id).or_default();
        plan.reconcile(physics, view, generated.generator.as_ref());
        // Bound retention work even when the view changes by a large distance.
        for _ in 0..plan.residents.len().min(MAX_CHUNKS_EVICTED_PER_TICK) {
            let position = plan.residents.pop_front().expect("bounded residency scan");
            if plan.wants(position) {
                plan.residents.push_back(position);
                continue;
            }
            let local = local_chunk_position(position).expect("loaded chunk has a local position");
            let resident = loaded.remove(&position).expect("tracked generated chunk");
            if coordinate.chunks.get(&local).is_some_and(|chunk| {
                (chunk.installation_revision, chunk.content_revision) == resident.version
            }) {
                remove_generated_chunk(&mut coordinate, position);
            }
        }
        let render_view = plan.view;
        let nonempty = plan.nonempty.as_ref();
        for (pending, lane, budget, render) in [
            (
                &mut plan.pending_physics,
                physics_generation,
                &mut physics_budget,
                false,
            ),
            (
                &mut plan.pending_render,
                render_generation,
                &mut render_budget,
                true,
            ),
        ] {
            let inspection_limit = if render {
                MAX_CHUNKS_EVICTED_PER_TICK
            } else {
                pending.len()
            };
            for _ in 0..inspection_limit {
                if *budget == 0 {
                    break;
                }
                let Some(position) = pending.pop_front() else {
                    break;
                };
                if render && !wants_render(render_view, nonempty, position) {
                    continue;
                }
                let local =
                    local_chunk_position(position).expect("desired chunk has a local position");
                if coordinate.chunks.contains_key(&local) {
                    continue;
                }
                let id = ChunkId {
                    local_coordinate_id: generated.id,
                    coordinate: position,
                };
                if !lane.pending.insert((entity, id)) {
                    continue;
                }
                if lane
                    .worker
                    .submit(ChunkGenerationJob {
                        id,
                        owner: entity,
                        epoch: Arc::clone(&plan.epoch),
                        generator: generated.generator.clone(),
                        installation: coordinate.incarnation,
                        solid,
                        cache_render,
                    })
                    .is_err()
                {
                    lane.pending.remove(&(entity, id));
                    pending.push_front(position);
                    log::error!("local chunk generation worker is closed");
                    break;
                }
                *budget -= 1;
            }
        }
    }
    world.loaded_chunks.retain(|id, _| active.contains(id));
    world.generation_plans.retain(|id, _| active.contains(id));
    if !physics_interests.matches(&desired_physics) {
        physics_interests.replace(desired_physics);
    }
}
// Publishes only results that still correspond to a pending and desired chunk.
fn commit_generated_chunks(
    voxels: Res<AtomicVoxelRegistry>,
    mut world: ResMut<LocalCoordinateServerWorld>,
    mut local_coordinates: Query<(&PcgLocalCoordinate, &mut LocalCoordinate)>,
) {
    let solid = voxels.generated_voxel(SOLID_MATERIAL_ID);
    for _ in 0..MAX_CHUNKS_GENERATED_PER_TICK {
        let Some(result) = take_generated(&mut world.physics_generation)
            .or_else(|| take_generated(&mut world.render_generation))
        else {
            break;
        };
        let id = result.id;
        let Some(plan) = world.generation_plans.get_mut(&id.local_coordinate_id) else {
            continue;
        };
        if !plan.wants(id.coordinate) {
            continue;
        }
        let Ok((generated, mut coordinate)) = local_coordinates.get_mut(result.owner) else {
            continue;
        };
        if generated.id != id.local_coordinate_id {
            continue;
        }
        let position =
            local_chunk_position(id.coordinate).expect("generated chunk fits local coordinates");
        if coordinate.chunks.contains_key(&position) {
            continue;
        }
        if !Arc::ptr_eq(&plan.epoch, &result.epoch)
            || !Arc::ptr_eq(&generated.generator, &result.generator)
            || result.installation != coordinate.incarnation
            || result.solid != solid
        {
            plan.retry(id.coordinate);
            continue;
        }
        coordinate.replace_chunk(position, result.stored);
        plan.residents.push_back(id.coordinate);
        let installed = &coordinate.chunks[&position];
        world
            .loaded_chunks
            .entry(id.local_coordinate_id)
            .or_default()
            .insert(
                id.coordinate,
                ResidentGeneration {
                    generated: result.chunk,
                    version: (installed.installation_revision, installed.content_revision),
                },
            );
    }
}

fn take_generated(lane: &mut GenerationLane) -> Option<ChunkGenerationResult> {
    let result = lane.worker.try_receive()?;
    assert!(lane.pending.remove(&(result.owner, result.id)));
    Some(result)
}
