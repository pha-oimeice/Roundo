//! Discrete, whole-object teleportation through block-attached portals.
//!
//! A portal is represented by a thin sensor collider carrying [`Portal`]. It
//! can be parented to the entity that owns the host block. Objects opt in by
//! placing [`TeleportObject::Discrete`] on their root entity (the rigid-body
//! entity when physics is involved). [`TeleportObject::Continuous`] is not
//! handled by this plugin.
//!
//! The endpoint positions and orientations map only the object's position;
//! endpoint scale is ignored. The object keeps its orientation, velocities,
//! accelerations, and all other physical properties.

pub mod attributes;
pub use attributes::{Portal, TeleportObject};

use avian3d::prelude::{
    CollisionStart, Collisions, PhysicsSchedule, PhysicsStepSystems, Position, RigidBodyColliders,
};
use bevy::prelude::{
    App, ChildOf, Commands, Component, Entity, GlobalTransform, IntoScheduleConfigs, MessageReader,
    Plugin, Quat, Query, Transform, Vec3,
};
use std::collections::HashSet;
use std::f32::consts::PI;

/// Installs authoritative portal teleportation into Avian's physics schedule.
///
/// Add this after `avian3d::PhysicsPlugins`.
pub struct RoundoPortalPlugin;

impl Plugin for RoundoPortalPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PhysicsSchedule,
            (release_departed_objects, teleport_entering_objects)
                .chain()
                .in_set(PhysicsStepSystems::Last),
        );
    }
}

/// Prevents an object mapped into the destination sensor from immediately
/// traversing the same portal pair in reverse.
#[derive(Component)]
struct PortalExitGuard {
    portal: Entity,
}

fn release_departed_objects(
    mut commands: Commands,
    collisions: Collisions,
    guarded_objects: Query<(Entity, &PortalExitGuard, Option<&RigidBodyColliders>)>,
) {
    for (object, guard, rigid_body_colliders) in &guarded_objects {
        let still_inside_destination = collisions.contains(object, guard.portal)
            || rigid_body_colliders.is_some_and(|colliders| {
                colliders
                    .into_iter()
                    .any(|collider| collisions.contains(collider, guard.portal))
            });

        if !still_inside_destination {
            commands.entity(object).remove::<PortalExitGuard>();
        }
    }
}

#[allow(clippy::type_complexity)]
fn teleport_entering_objects(
    mut commands: Commands,
    mut collision_starts: MessageReader<CollisionStart>,
    portals: Query<(&Portal, &GlobalTransform)>,
    parent_transforms: Query<&GlobalTransform>,
    teleport_objects: Query<&TeleportObject>,
    exit_guards: Query<&PortalExitGuard>,
    mut objects: Query<(
        &GlobalTransform,
        &mut Transform,
        Option<&ChildOf>,
        Option<&mut Position>,
    )>,
) {
    let mut teleported_this_step = HashSet::new();

    let started_collisions = collision_starts.read();
    for collision in started_collisions {
        let Some((source_entity, object_entity)) = portal_collision(collision, &portals) else {
            continue;
        };
        let Ok(TeleportObject::Discrete) = teleport_objects.get(object_entity) else {
            continue;
        };
        if teleported_this_step.contains(&object_entity) || {
            let exit_guard = exit_guards.get(object_entity);
            exit_guard.is_ok_and(|guard| guard.portal == source_entity)
        } {
            continue;
        }

        let Ok((source, source_transform)) = portals.get(source_entity) else {
            continue;
        };
        let destination_entity = source.destination();
        let Ok((_, destination_transform)) = portals.get(destination_entity) else {
            continue;
        };
        let Ok((global_transform, mut transform, parent, position)) =
            objects.get_mut(object_entity)
        else {
            continue;
        };

        let current_position = position
            .as_deref()
            .map_or_else(|| global_transform.translation(), |position| position.0);
        let mapped_position =
            map_position(source_transform, destination_transform, current_position);
        let local_translation = if let Some(parent) = parent {
            let Ok(parent_transform) = parent_transforms.get(parent.parent()) else {
                continue;
            };
            parent_transform
                .affine()
                .inverse()
                .transform_point3(mapped_position)
        } else {
            mapped_position
        };

        transform.translation = local_translation;
        if let Some(mut position) = position {
            position.0 = mapped_position;
        }
        teleported_this_step.insert(object_entity);

        commands.entity(object_entity).insert(PortalExitGuard {
            portal: destination_entity,
        });
    }
}

fn portal_collision(
    collision: &CollisionStart,
    portals: &Query<(&Portal, &GlobalTransform)>,
) -> Option<(Entity, Entity)> {
    if portals.contains(collision.collider1) {
        return Some((
            collision.collider1,
            collision.body2.unwrap_or(collision.collider2),
        ));
    }
    if portals.contains(collision.collider2) {
        return Some((
            collision.collider2,
            collision.body1.unwrap_or(collision.collider1),
        ));
    }
    None
}

fn map_position(source: &GlobalTransform, destination: &GlobalTransform, position: Vec3) -> Vec3 {
    let (_, source_rotation, source_translation) = source.to_scale_rotation_translation();
    let (_, destination_rotation, destination_translation) =
        destination.to_scale_rotation_translation();
    let turn_through_portal = Quat::from_rotation_y(PI);
    let rotation = destination_rotation * turn_through_portal * source_rotation.inverse();

    destination_translation + rotation * (position - source_translation)
}
