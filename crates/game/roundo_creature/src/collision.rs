//! Private Avian adapter.  Avian's character-controller types never cross the
//! Creature public API boundary.

use avian3d::{
    math::{ToF32Precision as _, ToRealPrecision as _},
    prelude::{
        Collider, MoveAndSlide, MoveAndSlideConfig, MoveAndSlideHitResponse, SpatialQueryFilter,
    },
};
use bevy::prelude::{Entity, Quat, Vec3};

pub(crate) struct CollisionResult {
    pub(crate) position: Vec3,
    pub(crate) velocity: Vec3,
    pub(crate) normals: Vec<Vec3>,
    pub(crate) blocked: bool,
}

pub(crate) fn move_aabb(
    mover: &MoveAndSlide,
    entity: Entity,
    aabb: &Collider,
    position: Vec3,
    velocity: Vec3,
    dt: std::time::Duration,
    stop_on_obstacle: bool,
) -> CollisionResult {
    let mut normals = Vec::new();
    let mut blocked = false;
    let mut config = MoveAndSlideConfig::default();
    // Avian defaults to 1 cm, which is visible at Creature scale and allows
    // grounded snapshots to alternate across that entire separation. A 1 mm
    // skin retains numerical separation without producing camera-height jitter.
    config.skin_width = 0.001;
    let output = mover.move_and_slide(
        aabb,
        position.real(),
        Quat::IDENTITY,
        velocity,
        dt,
        &config,
        &SpatialQueryFilter::from_excluded_entities([entity]),
        |hit| {
            let normal = hit.normal.as_vec3();
            normals.push(normal);
            // A tangential contact (including the floor) does not block a dash.
            if stop_on_obstacle && hit.velocity.dot(normal) < -f32::EPSILON * hit.velocity.length()
            {
                blocked = true;
                MoveAndSlideHitResponse::Abort
            } else {
                MoveAndSlideHitResponse::Accept
            }
        },
    );
    CollisionResult {
        position: output.position.f32(),
        velocity: output.projected_velocity,
        normals,
        blocked,
    }
}
