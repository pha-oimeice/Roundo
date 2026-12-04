use bevy::{
    animation::{AnimatedBy, AnimationTargetId},
    gltf::Gltf,
    prelude::*,
    world_serialization::{WorldAsset, WorldInstanceReady},
};
use roundo_creature::{
    BodyOrientation, GazeOrientation, GroundJumped, KinematicVelocity, LocalMovementView,
    LocomotionState,
};
use roundo_infrastructure::user_config::{
    ClientCharacterAnimationConfig, ClientCharacterSettingsConfig,
};
use std::{collections::BTreeSet, f32::consts::FRAC_PI_2, sync::Arc};

mod pose;
use pose::{PoseBlend, PoseGraph};

use super::{
    LocalCharacter,
    model::AvatarModelSelection,
    view::{LocalView, head_look_bounds, look_angles, look_response},
};
use crate::launcher::config_store::ClientConfigStore;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum MotionPose {
    Idle,
    Run,
    JumpStart,
    #[default]
    Airborne,
    Land,
}

#[derive(Component, Default)]
pub(super) struct CharacterAnimationMotion {
    pose: MotionPose,
    moving: bool,
    walking_backward: bool,
    pub(super) additional_actions: BTreeSet<String>,
}

impl CharacterAnimationMotion {
    fn ground_pose(&self) -> MotionPose {
        if self.moving {
            MotionPose::Run
        } else {
            MotionPose::Idle
        }
    }
}

pub(super) fn on_ground_jump(
    jump: On<GroundJumped>,
    mut characters: Query<&mut CharacterAnimationMotion>,
) {
    if let Ok(mut motion) = characters.get_mut(jump.entity) {
        motion.pose = MotionPose::JumpStart;
    }
}

pub(super) fn sample_character_motion(
    mut characters: Query<
        (
            &LocomotionState,
            &KinematicVelocity,
            &BodyOrientation,
            &GazeOrientation,
            &LocalMovementView,
            &mut CharacterAnimationMotion,
        ),
        With<LocalCharacter>,
    >,
) {
    for (locomotion, velocity, orientation, gaze, movement_view, mut motion) in &mut characters {
        let to_body = orientation.0.inverse();
        let body_velocity = to_body * velocity.0;
        let horizontal_velocity = body_velocity.xz();
        // BodyOrientation supplies the locomotion plane, not the camera-relative heading.
        let view_forward = movement_view.0.unwrap_or(gaze.0) * Vec3::NEG_Z;
        let forward = (to_body * view_forward).xz().normalize_or_zero();
        motion.moving = horizontal_velocity.length_squared() > f32::EPSILON;
        motion.walking_backward = horizontal_velocity.dot(forward) < -f32::EPSILON.sqrt();
        motion.pose = match (*locomotion, motion.pose) {
            (LocomotionState::Floating, MotionPose::JumpStart) if body_velocity.y > 0.0 => {
                MotionPose::JumpStart
            }
            (LocomotionState::Floating, _) => MotionPose::Airborne,
            (
                LocomotionState::Grounded,
                MotionPose::Airborne | MotionPose::JumpStart | MotionPose::Land,
            ) => MotionPose::Land,
            (LocomotionState::Grounded, _) => motion.ground_pose(),
        };
    }
}

#[derive(Component)]
pub(super) struct CharacterAnimationGraph(Arc<PoseGraph>);

impl CharacterAnimationGraph {
    pub(super) fn build(
        model: &Gltf,
        scene: &WorldAsset,
        config: &ClientCharacterSettingsConfig,
        clips: &mut Assets<AnimationClip>,
        graphs: &mut Assets<AnimationGraph>,
    ) -> Result<Self, String> {
        PoseGraph::build(model, scene, config, clips, graphs).map(|graph| Self(Arc::new(graph)))
    }
}

impl MotionPose {
    fn action(self, config: &ClientCharacterAnimationConfig) -> Option<&str> {
        match self {
            Self::Idle => None,
            Self::Run => Some(&config.run),
            Self::JumpStart => Some(&config.jump_start),
            Self::Airborne => Some(&config.airborne),
            Self::Land => Some(&config.land),
        }
    }
}

#[derive(Component)]
pub(super) struct CharacterAnimationPlayback {
    character: Entity,
    model: Entity,
    head: Entity,
    graph: Arc<PoseGraph>,
    current: Option<MotionPose>,
    blend: PoseBlend,
    look: HeadLookState,
}

#[derive(Default)]
struct HeadLookState {
    facing: Option<Quat>,
    offset: Vec2,
    uncorrected_head: Option<Quat>,
}

pub(super) fn bind_character_animation(
    ready: On<WorldInstanceReady>,
    mut commands: Commands,
    mut selection: ResMut<AvatarModelSelection>,
    models: Query<(&ChildOf, &CharacterAnimationGraph)>,
    children: Query<&Children>,
    players: Query<(), With<AnimationPlayer>>,
    targets: Query<(&AnimationTargetId, &AnimatedBy)>,
) {
    let binding = (|| -> Result<(), String> {
        let (body, animation) = models
            .get(ready.entity)
            .map_err(|_| "The avatar instance lacks its body or animation graph.")?;
        let mut descendants = children
            .iter_descendants(ready.entity)
            .filter(|entity| players.contains(*entity));
        let player = descendants
            .next()
            .filter(|_| descendants.next().is_none())
            .ok_or("The avatar instance must have exactly one animation player.")?;
        let mut heads = children.iter_descendants(ready.entity).filter(|&entity| {
            targets
                .get(entity)
                .is_ok_and(|(&target, owner)| target == animation.0.head && owner.0 == player)
        });
        let head = heads
            .next()
            .filter(|_| heads.next().is_none())
            .ok_or("The avatar instance must have exactly one bound head joint.")?;
        commands.entity(player).insert((
            AnimationGraphHandle(animation.0.handle.clone()),
            CharacterAnimationPlayback {
                character: body.parent(),
                model: ready.entity,
                head,
                graph: Arc::clone(&animation.0),
                current: None,
                blend: PoseBlend::default(),
                look: HeadLookState::default(),
            },
        ));
        Ok(())
    })();
    selection.finish(ready.entity, binding, &mut commands);
}

pub(super) fn play_character_motion(
    time: Res<Time>,
    config: Res<ClientConfigStore>,
    mut characters: Query<&mut CharacterAnimationMotion>,
    mut players: Query<(&mut AnimationPlayer, &mut CharacterAnimationPlayback)>,
    mut bones: Query<&mut Transform>,
) -> bevy::ecs::error::Result {
    let settings = &config.settings().character.animations;
    for (mut player, mut playback) in &mut players {
        let playback = &mut *playback;
        let mut motion = characters
            .get_mut(playback.character)
            .expect("local animation player has a live character");
        let mut pose = motion.pose;
        if playback.current == Some(pose)
            && let Some(action) = pose.action(settings)
            && playback.graph.is_finished(&player, action)
        {
            pose = match pose {
                MotionPose::JumpStart => MotionPose::Airborne,
                MotionPose::Land => motion.ground_pose(),
                _ => pose,
            };
        }
        let action = pose.action(settings);
        let selected = playback.graph.select(action, &motion.additional_actions)?;
        motion.pose = pose;
        if let Some(base) = playback.look.uncorrected_head.take() {
            bones
                .get_mut(playback.head)
                .expect("bound head joint has a transform")
                .rotation = base;
        }
        playback.blend.update(
            &playback.graph,
            &mut player,
            selected,
            time.delta_secs(),
            settings.transition_seconds,
        );
        if pose == MotionPose::Run {
            playback
                .graph
                .set_reversed(&mut player, &settings.run, motion.walking_backward);
        }
        playback.current = Some(pose);
    }
    Ok(())
}

pub(super) fn apply_character_look(
    time: Res<Time>,
    config: Res<ClientConfigStore>,
    mut players: Query<(&AnimationPlayer, &mut CharacterAnimationPlayback)>,
    characters: Query<&GazeOrientation, With<LocalCharacter>>,
    view: Option<Single<(&ChildOf, &LocalView)>>,
    hierarchy: Query<&ChildOf>,
    mut transforms: ParamSet<(TransformHelper, Query<&mut Transform>)>,
) {
    let settings = &config.settings().character.head_look;
    let body_response = look_response(time.delta_secs(), settings.body_follow_seconds);
    let head_response = look_response(time.delta_secs(), settings.head_follow_seconds);
    let forward = Vec3::from_array(settings.head_forward).normalize();
    let (lower, upper) = head_look_bounds(settings);
    let view = view.map(|view| view.into_inner());

    for (player, mut playback) in &mut players {
        let gaze = characters
            .get(playback.character)
            .expect("bound character has a logical gaze");
        let head_parent = hierarchy
            .get(playback.head)
            .expect("bound head joint has a parent")
            .parent();
        let (model_world, head_parent_world) = {
            let helpers = transforms.p0();
            let rotation = |entity| {
                helpers
                    .compute_global_transform(entity)
                    .expect("bound rig has a complete transform hierarchy")
                    .rotation()
                    .normalize()
            };
            (rotation(playback.model), rotation(head_parent))
        };
        let mut poses = transforms.p1();
        let [mut model, mut head] = poses
            .get_many_mut([playback.model, playback.head])
            .expect("bound model and head joint have distinct transforms");

        let gaze_forward = gaze.0 * Vec3::NEG_Z;
        let orbit_torso = view
            .filter(|(owner, _)| owner.parent() == playback.character)
            .and_then(|(_, view)| view.orbit_torso());
        let (facing, offset) = if let Some(torso) = orbit_torso {
            // The fixed input step already scaled and bounded the orbit gaze.
            let offset = look_angles(torso.inverse() * gaze_forward).clamp(lower, upper);
            (torso, offset)
        } else {
            let goal_facing = Quat::from_rotation_y(look_angles(gaze_forward).x);
            let facing = playback.look.facing.map_or(goal_facing, |previous| {
                previous.slerp(goal_facing, body_response).normalize()
            });
            let goal_offset =
                look_angles(facing.inverse() * gaze_forward) * settings.follow_fraction;
            let offset = playback
                .look
                .offset
                .lerp(goal_offset.clamp(lower, upper), head_response);
            (facing, offset)
        };
        playback.look.facing = Some(facing);
        playback.look.offset = offset;

        // Change the visual root, without rotating the execution body or its collider.
        let model_parent_world = model_world * model.rotation.inverse();
        model.rotation = (model_parent_world.inverse() * facing).normalize();

        let parent_in_model = (model_world.inverse() * head_parent_world).normalize();
        let animated = look_angles(parent_in_model * head.rotation * forward);
        // Level the head in proportion to its own default-pose contribution.
        let idle_weight = player
            .animation(playback.graph.head_idle)
            .map_or(0.0, |idle| idle.weight());
        let idle_yaw = if orbit_torso.is_some() {
            offset.x
        } else {
            animated.x + offset.x
        };
        let idle_adjustment =
            (Vec2::new(idle_yaw, offset.y).clamp(lower, upper) - animated).clamp(lower, upper);
        let adjustment = offset.lerp(idle_adjustment, idle_weight);
        let pitch = adjustment
            .y
            .clamp(-FRAC_PI_2 - animated.y, FRAC_PI_2 - animated.y);
        let pitch_axis = Quat::from_rotation_y(animated.x) * Vec3::X;
        let turn = Quat::from_rotation_y(adjustment.x) * Quat::from_axis_angle(pitch_axis, pitch);
        let base = head.rotation;
        playback.look.uncorrected_head = Some(base);
        head.rotation = (parent_in_model.inverse() * turn * parent_in_model * base).normalize();
    }
}
