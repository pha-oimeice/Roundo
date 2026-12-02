//! Temporary physical coverage for explicitly requested static chunks.

use super::{
    CoordinateIncarnation, LocalCoordinate, LocalCoordinateIdentity, LocalCoordinateSet,
    data::CHUNK_EDGE_LENGTH, physics::LocalCoordinatePhysicsState, world_interaction::Runtime,
};
use avian3d::{
    collider_tree::{ColliderTreeProxyKey, ColliderTrees},
    math::ToRealPrecision as _,
    prelude::{Collider, ColliderOf, RigidBody, Sensor, SpatialQuery, SpatialQueryFilter},
};
use bevy::prelude::*;
use std::collections::{HashMap, HashSet};

/// Fixed-step publication of temporary collision for static voxel coordinates.
/// Motion consumers that update demands in this schedule must order that work
/// before this set and query collision after it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub struct StaticChunkBarrierSync;

#[derive(Resource, Default)]
pub(super) struct StaticChunkBarriers(HashMap<Entity, CoordinateBarriers>);

struct CoordinateBarriers {
    installation: CoordinateIncarnation,
    entities: HashMap<IVec3, Entity>,
}

impl StaticChunkBarriers {
    pub(super) fn queryable(
        &self,
        coordinate: CoordinateIncarnation,
        position: IVec3,
        colliders: &Query<&ColliderTreeProxyKey, With<Collider>>,
        trees: &ColliderTrees,
    ) -> bool {
        self.0.get(&coordinate.entity()).is_some_and(|entry| {
            entry.installation == coordinate
                && entry
                    .entities
                    .get(&position)
                    .is_some_and(|&entity| collider_is_queryable(entity, colliders, trees))
        })
    }
}

pub(super) fn collider_is_queryable(
    entity: Entity,
    colliders: &Query<&ColliderTreeProxyKey, With<Collider>>,
    trees: &ColliderTrees,
) -> bool {
    colliders.get(entity).is_ok_and(|&key| {
        key != ColliderTreeProxyKey::PLACEHOLDER
            && trees
                .get_proxy(key)
                .is_some_and(|proxy| proxy.collider == entity)
    })
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<StaticChunkBarriers>().add_systems(
        FixedUpdate,
        sync_static_barriers
            .in_set(StaticChunkBarrierSync)
            .after(LocalCoordinateSet::ApplyCrud),
    );
}

fn sync_static_barriers(
    mut commands: Commands,
    mut barriers: ResMut<StaticChunkBarriers>,
    demands: Option<Res<Runtime>>,
    trees: Option<Res<ColliderTrees>>,
    spatial: Option<SpatialQuery>,
    coordinates: Query<(
        Entity,
        &LocalCoordinate,
        &LocalCoordinateIdentity,
        &RigidBody,
        &GlobalTransform,
        Option<&LocalCoordinatePhysicsState>,
    )>,
    colliders: Query<&ColliderTreeProxyKey, With<Collider>>,
    bodies: Query<&RigidBody, Without<LocalCoordinate>>,
    parents: Query<&ColliderOf>,
    sensors: Query<(), With<Sensor>>,
) {
    let (Some(demands), Some(trees), Some(spatial)) =
        (demands.as_deref(), trees.as_deref(), spatial)
    else {
        barriers
            .0
            .drain()
            .for_each(|(_, entry)| retire(entry, &mut commands));
        return;
    };
    let mut active = HashSet::new();
    for (owner, coordinate, identity, body, transform, physics) in &coordinates {
        let Some(installation) = coordinate.incarnation else {
            continue;
        };
        if !body.is_static() || installation.entity() != owner {
            continue;
        }
        let regions = demands.regions(owner, coordinate, Some(identity));
        if regions.is_empty() {
            continue;
        }
        active.insert(owner);
        if barriers
            .0
            .get(&owner)
            .is_some_and(|entry| entry.installation != installation)
        {
            retire(barriers.0.remove(&owner).unwrap(), &mut commands);
        }
        let entry = barriers
            .0
            .entry(owner)
            .or_insert_with(|| CoordinateBarriers {
                installation,
                entities: HashMap::new(),
            });
        let requested = regions
            .into_iter()
            .flat_map(super::PhysicsDemandRegion::positions)
            .filter(|position| {
                !physics.is_some_and(|state| {
                    state.has_coverage(coordinate, *position, &colliders, trees)
                }) || !coordinate.chunks.contains_key(position)
            })
            .collect::<HashSet<_>>();
        entry.entities.retain(|position, entity| {
            if requested.contains(position) && colliders.contains(*entity) {
                return true;
            }
            commands.entity(*entity).try_despawn();
            false
        });
        let edge = CHUNK_EDGE_LENGTH as f32;
        let (scale, rotation, _) = transform.to_scale_rotation_translation();
        assert!(
            scale.is_finite() && scale.abs().cmpgt(Vec3::ZERO).all() && rotation.is_finite(),
            "static chunk barriers require a finite, nondegenerate coordinate transform"
        );
        for position in requested {
            let std::collections::hash_map::Entry::Vacant(slot) = entry.entities.entry(position)
            else {
                continue;
            };
            let local_center = (position.as_vec3() + Vec3::splat(0.5)) * edge;
            let size = scale.abs() * edge;
            let candidate = Collider::cuboid(size.x, size.y, size.z);
            let mut occupied = false;
            spatial.shape_intersections_callback(
                &candidate,
                transform.transform_point(local_center).real(),
                rotation,
                &SpatialQueryFilter::default(),
                |entity| {
                    if !sensors.contains(entity) {
                        let body = parents.get(entity).map_or(entity, |parent| parent.body);
                        occupied |= bodies.get(body).is_ok_and(|body| !body.is_static());
                    }
                    !occupied
                },
            );
            if !occupied {
                slot.insert(
                    commands
                        .spawn((
                            Transform::from_translation(local_center),
                            Collider::cuboid(edge, edge, edge),
                            ChildOf(owner),
                        ))
                        .id(),
                );
            }
        }
    }
    barriers.0.retain(|owner, entry| {
        if active.contains(owner) {
            return true;
        }
        for entity in entry.entities.values() {
            commands.entity(*entity).try_despawn();
        }
        false
    });
}

fn retire(entry: CoordinateBarriers, commands: &mut Commands) {
    for entity in entry.entities.into_values() {
        commands.entity(entity).try_despawn();
    }
}
