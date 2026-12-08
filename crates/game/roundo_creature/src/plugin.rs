mod solver;

use crate::crouch::commit_crouch;
use bevy::{
    ecs::schedule::ScheduleLabel,
    prelude::{
        App, Component, Entity, EntityEvent, FixedUpdate, IntoScheduleConfigs, Plugin, SystemSet,
        Vec3, World,
    },
};
use solver::{solve_creatures, sync_movement_aabbs};

#[derive(Component, Clone, Copy)]
struct GroundContact {
    normal: Vec3,
}

/// Prevents held vertical input from triggering another jump immediately after landing.
#[derive(Component, Clone, Copy)]
struct JumpInputLatch;

/// The motion solver accepted a ground jump and committed its resulting motion.
#[derive(EntityEvent)]
pub struct GroundJumped {
    pub entity: Entity,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub struct CreatureMotionSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, ScheduleLabel)]
struct CreatureMotionSchedule;

pub struct CreatureMotionPlugin;
impl Plugin for CreatureMotionPlugin {
    fn build(&self, app: &mut App) {
        app.init_schedule(CreatureMotionSchedule)
            .add_systems(
                CreatureMotionSchedule,
                (commit_crouch, sync_movement_aabbs, solve_creatures).chain(),
            )
            .add_systems(
                FixedUpdate,
                (
                    commit_crouch
                        .in_set(CreatureMotionSet)
                        .before(sync_movement_aabbs),
                    sync_movement_aabbs.before(solve_creatures),
                    solve_creatures.in_set(CreatureMotionSet),
                ),
            );
    }
}

/// Runs the same motion systems without re-entering FixedUpdate.
pub fn commit_creature_motion(world: &mut World) {
    world.run_schedule(CreatureMotionSchedule);
    world.flush();
}
