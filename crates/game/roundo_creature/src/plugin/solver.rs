//! World-aligned AABB motion solving and local physical input validation.

use super::{GroundContact, GroundJumped, JumpInputLatch};
use crate::{
    AabbDimensions, BodyOrientation, CommittedActions, ContactTolerance, Crouch, Dash,
    EnvironmentSample, GazeAction, GazeControl, GazeOrientation, GroundActionFrame, GroundActions,
    GroundHorizontalMovement, GroundJump, GroundLocomotion, KinematicVelocity, LocalMovementView,
    LocomotionState, MovementAction,
    collision::move_aabb,
    formula::{snap_distance, surface_direction, surface_is_legal},
};
use avian3d::{
    math::ToRealPrecision as _,
    prelude::{
        Collider, MoveAndSlide, RigidBody, Sensor, ShapeCastConfig, SpatialQuery,
        SpatialQueryFilter,
    },
};
use bevy::prelude::{
    Commands, DetectChanges, DetectChangesMut, Dir3, Entity, Fixed, Quat, Query, Ref, Res, Time,
    Transform, Vec3, With,
};

/// The same derived shape is used by Avian physics, sweeps and support probes.
/// Runs even for blocked/duplicate motion ticks: gating cannot leave a rotated
/// collider or an externally replaced shape installed on a Creature.
pub(super) fn sync_movement_aabbs(
    mut creatures: Query<(Ref<AabbDimensions>, &mut Collider, &mut Transform), With<RigidBody>>,
) {
    for (dimensions, mut collider, mut transform) in &mut creatures {
        if dimensions.is_changed() || collider.is_changed() {
            *collider = dimensions.collider();
        }
        if transform.rotation != Quat::IDENTITY {
            transform.rotation = Quat::IDENTITY;
        }
        if transform.scale != Vec3::ONE {
            transform.scale = Vec3::ONE;
        }
    }
}

#[allow(clippy::type_complexity)]
pub(super) fn solve_creatures(
    time: Res<Time<Fixed>>,
    mover: MoveAndSlide,
    spatial: SpatialQuery,
    sensors: Query<(), bevy::prelude::With<Sensor>>,
    mut creatures: Query<
        (
            Entity,
            &mut KinematicVelocity,
            &mut Transform,
            &mut BodyOrientation,
            &mut GazeOrientation,
            (
                Option<&MovementAction>,
                Option<&LocalMovementView>,
                Option<&mut Dash>,
                Option<&mut GroundActions>,
                Option<&Crouch>,
                Option<&mut CommittedActions>,
            ),
            Option<(&mut GazeAction, &GazeControl)>,
            Option<&EnvironmentSample>,
            &mut LocomotionState,
            Option<(&GroundLocomotion, &GroundHorizontalMovement)>,
            Option<&GroundJump>,
            &ContactTolerance,
            Option<&GroundContact>,
            Option<&JumpInputLatch>,
            &Collider,
        ),
        (With<RigidBody>, With<AabbDimensions>),
    >,
    mut commands: Commands,
) {
    let dt = time.delta();
    let dt_seconds = dt.as_secs_f32();
    if dt.is_zero() {
        return;
    }
    for (
        entity,
        mut velocity,
        mut transform,
        mut body,
        mut gaze,
        (movement, movement_view, mut dash, mut ground_actions, crouch, committed_actions),
        mut gaze_intent,
        environment,
        mut state,
        ground_ability,
        jump_ability,
        tolerance,
        previous_contact,
        jump_latch,
        aabb,
    ) in &mut creatures
    {
        if !valid_motion_inputs(velocity.0, transform.translation) {
            continue;
        }
        let environment = environment.copied().unwrap_or_default();
        if let Some((intent, _)) = &mut gaze_intent {
            let yaw = Quat::from_axis_angle(body.0 * Vec3::Y, intent.yaw_delta);
            let yawed = (yaw * gaze.0).normalize();
            let pitch = Quat::from_axis_angle(yawed * Vec3::X, intent.pitch_delta);
            gaze.0 = (pitch * yawed).normalize();
            **intent = GazeAction::default();
        }

        let support_force = environment.gravity;
        let support_direction = support_force.normalize_or_zero();
        let was_grounded = *state == LocomotionState::Grounded;
        let has_jump_ability = ground_ability.is_some() && jump_ability.is_some();
        let was_hovering =
            *state == LocomotionState::Hovering && ground_actions.is_some() && has_jump_ability;
        let probe_support = ground_actions
            .as_deref()
            .is_some_and(GroundActions::needs_support_probe)
            || dash.as_deref().is_some_and(Dash::needs_support_probe);
        let fallback = previous_contact
            .filter(|_| !probe_support)
            .map(|contact| contact.normal);
        let support = if was_hovering && !probe_support {
            None
        } else {
            fallback.or_else(|| {
                ground_normal(
                    &spatial,
                    &sensors,
                    entity,
                    aabb,
                    &transform,
                    tolerance.0,
                    support_direction,
                )
            })
        };
        let grounded_support = support.filter(|normal| surface_is_legal(support_force, *normal));
        let input = movement.copied().unwrap_or_default();
        let jump_requested = input.local_axis[1] > 0.1;
        if !jump_requested && jump_latch.is_some() {
            commands.entity(entity).remove::<JumpInputLatch>();
        }

        let movement_rotation = movement_view.and_then(|view| view.0).unwrap_or(gaze.0);
        // Environmental up defines the locomotion frame only. The movement
        // AABB always retains the world's axes, including under sideways gravity.
        let body_up = -support_direction;
        let locomotion_body = (body_up.length_squared() > f32::EPSILON)
            .then(|| Quat::from_rotation_arc(Vec3::Y, body_up));
        let mut hovering = was_hovering;
        let mut jump_pressed = false;
        if let Some(actions) = &mut ground_actions {
            let presses = std::mem::take(&mut actions.jump.presses);
            jump_pressed = presses != 0;
            let airborne = matches!(
                *state,
                LocomotionState::Floating | LocomotionState::Hovering
            );
            if actions.advance_hover(presses, airborne && has_jump_ability) {
                hovering = !was_hovering;
            }
        }
        let ground_ready = ground_actions
            .as_ref()
            .and_then(|actions| actions.scheduled_frame())
            .is_none();
        let allow_dash_start = !was_hovering && !hovering && ground_ready;
        let dash_step = dash.as_deref_mut().and_then(|dash| {
            dash.step(entity, dt, allow_dash_start, || {
                let mut axis = Vec3::from_array(input.local_axis).with_y(0.0);
                if axis == Vec3::ZERO {
                    axis = Vec3::Z;
                }
                let frame = locomotion_body.unwrap_or(body.0);
                let normal = grounded_support.unwrap_or_else(|| frame * Vec3::Y);
                let heading =
                    surface_direction(axis, movement_rotation, normal, frame * Vec3::NEG_Z);
                Dir3::new(heading).expect("the dash plane has a valid tangent")
            })
        });
        let ground_step = ground_actions.as_mut().and_then(|actions| {
            actions.advance_ground(
                jump_pressed,
                was_grounded
                    && grounded_support.is_some()
                    && has_jump_ability
                    && dash_step.is_none(),
            )
        });
        let mut jumped = false;
        if let Some(step) = &dash_step {
            velocity.0 = step.velocity;
        } else if hovering {
            let ascend = ground_actions
                .as_ref()
                .is_some_and(|actions| actions.jump.held);
            let descend = crouch.is_some_and(|crouch| crouch.requested);
            let (settings, _) = ground_ability.expect("hover has locomotion settings");
            velocity.0 = hover_velocity(
                input,
                f32::from(ascend) - f32::from(descend),
                settings.max_speed,
                movement_rotation,
                locomotion_body.unwrap_or(body.0),
            );
        } else {
            velocity.0 += support_force * dt_seconds;
            if let (Some(normal), Some((settings, _))) = (grounded_support, ground_ability) {
                apply_ground_control(
                    &mut velocity.0,
                    if ground_step == Some(GroundActionFrame::LandRecovery) {
                        MovementAction::default()
                    } else {
                        input
                    },
                    *settings,
                    movement_rotation,
                    body.0,
                    normal,
                    dt_seconds,
                );
                let takeoff = if ground_actions.is_some() {
                    ground_step == Some(GroundActionFrame::JumpTakeoff)
                } else {
                    jump_requested && jump_latch.is_none() && jump_ability.is_some()
                };
                if takeoff {
                    let tangent = velocity.0 - normal * velocity.0.dot(normal);
                    velocity.0 = tangent + normal * settings.jump_speed;
                    jumped = true;
                    if ground_actions.is_none() {
                        commands.entity(entity).insert(JumpInputLatch);
                    }
                }
            }
        }

        let result = move_aabb(&mover, entity, aabb, transform.translation, velocity.0, dt);
        transform.translation = result.position;
        velocity.0 = result.velocity;

        // Hovering and deliberate takeoff cannot be reclassified by floor contact.
        let contact = if jumped || hovering {
            None
        } else {
            result
                .normals
                .into_iter()
                .find(|normal| surface_is_legal(support_force, *normal))
                .or_else(|| {
                    grounded_support.and_then(|normal| {
                        let tangent = velocity.0 - normal * velocity.0.dot(normal);
                        let distance = snap_distance(tangent.length() * dt_seconds, tolerance.0);
                        ground_normal(
                            &spatial,
                            &sensors,
                            entity,
                            aabb,
                            &transform,
                            distance,
                            support_direction,
                        )
                        .filter(|candidate| surface_is_legal(support_force, *candidate))
                    })
                })
        };
        if let Some(normal) = contact {
            *state = LocomotionState::Grounded;
            commands.entity(entity).insert(GroundContact { normal });
        } else {
            *state = if hovering {
                LocomotionState::Hovering
            } else {
                LocomotionState::Floating
            };
            commands.entity(entity).remove::<GroundContact>();
        }
        if !hovering && let Some(actions) = &mut ground_actions {
            actions.commit_support(was_grounded, contact.is_some());
        }
        if let Some(mut committed) = committed_actions {
            let ground = if jumped {
                Some(GroundActionFrame::JumpTakeoff)
            } else {
                ground_step.filter(|frame| match frame {
                    GroundActionFrame::LandRecovery => true,
                    GroundActionFrame::JumpTakeoff => false,
                    GroundActionFrame::JumpWindup => {
                        ground_actions
                            .as_ref()
                            .and_then(|actions| actions.scheduled_frame())
                            == Some(*frame)
                    }
                })
            };
            committed.set_if_neq(CommittedActions {
                dash: dash_step.as_ref().map(|step| step.phase),
                ground,
            });
        }
        if let Some(step) = dash_step {
            let ended = dash
                .as_deref_mut()
                .expect("dash step has a dash state")
                .commit_step(entity);
            if let Some(started) = step.starts_dash {
                commands.trigger(started);
            }
            if let Some(ended) = ended {
                velocity.0 = Vec3::ZERO;
                commands.trigger(ended);
            }
        }
        if let Some(orientation) = locomotion_body {
            body.0 = orientation;
        }
        if jumped {
            commands.trigger(GroundJumped { entity });
        }
    }
}

fn valid_motion_inputs(velocity: Vec3, position: Vec3) -> bool {
    velocity.is_finite() && position.is_finite()
}

fn hover_velocity(
    input: MovementAction,
    vertical: f32,
    speed: f32,
    gaze: Quat,
    body: Quat,
) -> Vec3 {
    let axis = Vec3::from_array(input.local_axis).with_y(0.0);
    let up = body * Vec3::Y;
    let direction = surface_direction(axis, gaze, up, body * Vec3::NEG_Z);
    let desired = direction * axis.length().min(1.0) + up * vertical;
    desired.clamp_length_max(1.0) * speed
}

fn apply_ground_control(
    velocity: &mut Vec3,
    input: MovementAction,
    settings: GroundLocomotion,
    gaze: Quat,
    body: Quat,
    normal: Vec3,
    dt_seconds: f32,
) {
    let axis = Vec3::from_array(input.local_axis);
    let strength = Vec3::new(axis.x, 0.0, axis.z).length().min(1.0);
    let heading = body * Vec3::NEG_Z;
    let direction = surface_direction(axis, gaze, normal, heading);
    let target_tangent = direction * settings.max_speed * strength;
    let current_normal = normal * velocity.dot(normal);
    let current_tangent = *velocity - current_normal;
    let acceleration = if strength > f32::EPSILON {
        settings.acceleration
    } else {
        settings.braking_acceleration
    };
    let delta = target_tangent - current_tangent;
    let next_tangent = current_tangent + delta.clamp_length_max(acceleration * dt_seconds);
    *velocity = current_normal + next_tangent;
}

fn ground_normal(
    spatial: &SpatialQuery,
    sensors: &Query<(), bevy::prelude::With<Sensor>>,
    entity: Entity,
    aabb: &Collider,
    transform: &Transform,
    distance: f32,
    direction: Vec3,
) -> Option<Vec3> {
    let direction = Dir3::new(direction).ok()?;
    let config = ShapeCastConfig::from_max_distance(distance.max(0.0));
    spatial
        .cast_shape_predicate(
            aabb,
            transform.translation.real(),
            Quat::IDENTITY,
            direction,
            &config,
            &SpatialQueryFilter::from_excluded_entities([entity]),
            &|hit| !sensors.contains(hit),
        )
        .map(|hit| hit.normal1)
}
