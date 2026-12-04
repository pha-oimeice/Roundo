use bevy::{
    animation::{AnimatedBy, AnimationTargetId},
    gltf::Gltf,
    mesh::skinning::SkinnedMesh,
    prelude::*,
    world_serialization::{WorldAsset, WorldInstanceReady},
};
use roundo_creature::{
    BodyOrientation, GazeOrientation, GroundJumped, KinematicVelocity, LocomotionState,
};
use roundo_infrastructure::user_config::ClientCharacterSettingsConfig;
use std::{collections::HashSet, f32::consts::FRAC_PI_2};

use super::{
    LocalCharacter,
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
            &mut CharacterAnimationMotion,
        ),
        With<LocalCharacter>,
    >,
) {
    for (locomotion, velocity, orientation, mut motion) in &mut characters {
        let body_velocity = orientation.0.inverse() * velocity.0;
        motion.moving = body_velocity.xz().length_squared() > f32::EPSILON;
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
pub(super) struct CharacterAnimationGraph {
    handle: Handle<AnimationGraph>,
    nodes: MotionNodes,
    head: AnimationTargetId,
}

#[derive(Clone, Copy)]
struct MotionNodes {
    idle: AnimationNodeIndex,
    run: AnimationNodeIndex,
    jump_start: AnimationNodeIndex,
    airborne: AnimationNodeIndex,
    land: AnimationNodeIndex,
}

impl MotionNodes {
    fn for_pose(self, pose: MotionPose) -> AnimationNodeIndex {
        match pose {
            MotionPose::Idle => self.idle,
            MotionPose::Run => self.run,
            MotionPose::JumpStart => self.jump_start,
            MotionPose::Airborne => self.airborne,
            MotionPose::Land => self.land,
        }
    }
}

impl CharacterAnimationGraph {
    pub(super) fn build(
        model: &Gltf,
        scene: &WorldAsset,
        config: &ClientCharacterSettingsConfig,
        clips: &Assets<AnimationClip>,
        graphs: &mut Assets<AnimationGraph>,
    ) -> Result<Self, String> {
        let mut players = scene
            .world
            .iter_entities()
            .filter(|entity| entity.contains::<AnimationPlayer>());
        let player = players
            .next()
            .filter(|_| players.next().is_none())
            .ok_or("The default scene must contain exactly one animation player.")?;
        let joints: HashSet<_> = scene
            .world
            .iter_entities()
            .filter_map(|entity| entity.get::<SkinnedMesh>())
            .flat_map(|skin| skin.joints.iter().copied())
            .collect();
        let mut targets = HashSet::new();
        let mut repeated = HashSet::new();
        let mut head = None;
        let head_name = config.head_look.head_bone.as_str();
        for entity in scene.world.iter_entities().filter(|entity| {
            entity
                .get::<AnimatedBy>()
                .is_some_and(|owner| owner.0 == player.id())
        }) {
            let Some(&target) = entity.get::<AnimationTargetId>() else {
                continue;
            };
            if !targets.insert(target) {
                repeated.insert(target);
            }
            if joints.contains(&entity.id())
                && entity.contains::<Transform>()
                && entity.contains::<ChildOf>()
                && entity
                    .get::<Name>()
                    .is_some_and(|name| name.as_str() == head_name)
                && head.replace(target).is_some()
            {
                return Err(format!("head_look.head_bone: `{head_name}` is ambiguous."));
            }
        }
        let head = head.ok_or_else(|| {
            format!("head_look.head_bone: `{head_name}` is not a joint on the animated rig.")
        })?;
        if repeated.contains(&head) {
            return Err(format!(
                "head_look.head_bone: `{head_name}` has a non-unique animation target."
            ));
        }

        let mut graph = AnimationGraph::new();
        let mut add_clip = |role: &str, name: &str| -> Result<AnimationNodeIndex, String> {
            let handle = model
                .named_animations
                .get(name)
                .ok_or_else(|| format!("animations.{role}: clip `{name}` does not exist."))?;
            let clip = clips
                .get(handle)
                .ok_or_else(|| format!("animations.{role}: clip `{name}` is not loaded."))?;
            if !clip.duration().is_finite() || clip.duration() <= 0.0 {
                return Err(format!(
                    "animations.{role}: clip `{name}` must have a positive duration."
                ));
            }
            if clip.curves().is_empty()
                || !clip.curves().keys().all(|target| targets.contains(target))
            {
                return Err(format!(
                    "animations.{role}: clip `{name}` does not target this scene's rig."
                ));
            }
            Ok(graph.add_clip(handle.clone(), 1.0, graph.root))
        };
        let names = &config.animations;
        let nodes = MotionNodes {
            idle: add_clip("idle", &names.idle)?,
            run: add_clip("run", &names.run)?,
            jump_start: add_clip("jump_start", &names.jump_start)?,
            airborne: add_clip("airborne", &names.airborne)?,
            land: add_clip("land", &names.land)?,
        };
        Ok(Self {
            handle: graphs.add(graph),
            nodes,
            head,
        })
    }
}

#[derive(Component)]
pub(super) struct CharacterAnimationPlayback {
    character: Entity,
    model: Entity,
    head: Entity,
    nodes: MotionNodes,
    current: Option<MotionPose>,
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
    models: Query<(&ChildOf, &CharacterAnimationGraph)>,
    children: Query<&Children>,
    players: Query<(), With<AnimationPlayer>>,
    targets: Query<(&AnimationTargetId, &AnimatedBy)>,
) {
    let (body, animation) = models
        .get(ready.entity)
        .expect("local model has an animation graph");
    let mut descendants = children
        .iter_descendants(ready.entity)
        .filter(|entity| players.contains(*entity));
    let player = descendants
        .next()
        .filter(|_| descendants.next().is_none())
        .expect("validated character scene has one animation player");
    let mut heads = children.iter_descendants(ready.entity).filter(|&entity| {
        targets
            .get(entity)
            .is_ok_and(|(&target, owner)| target == animation.head && owner.0 == player)
    });
    let head = heads
        .next()
        .filter(|_| heads.next().is_none())
        .expect("validated character scene has one head joint");
    commands.entity(player).insert((
        AnimationGraphHandle(animation.handle.clone()),
        CharacterAnimationPlayback {
            character: body.parent(),
            model: ready.entity,
            head,
            nodes: animation.nodes,
            current: None,
            look: HeadLookState::default(),
        },
    ));
}

pub(super) fn play_character_motion(
    mut characters: Query<&mut CharacterAnimationMotion>,
    mut players: Query<(&mut AnimationPlayer, &mut CharacterAnimationPlayback)>,
    mut bones: Query<&mut Transform>,
) {
    for (mut player, mut playback) in &mut players {
        // Remove our last offset even when the next clip does not animate the head.
        if let Some(base) = playback.look.uncorrected_head.take() {
            bones
                .get_mut(playback.head)
                .expect("bound head joint has a transform")
                .rotation = base;
        }
        let mut motion = characters
            .get_mut(playback.character)
            .expect("local animation player has a live character");

        if playback.current == Some(motion.pose) {
            let active = player
                .animation(playback.nodes.for_pose(motion.pose))
                .expect("motion pose has a playing clip");
            if !active.is_finished() {
                continue;
            }
            motion.pose = match motion.pose {
                MotionPose::JumpStart => MotionPose::Airborne,
                MotionPose::Land => motion.ground_pose(),
                _ => continue,
            };
        }

        let node = playback.nodes.for_pose(motion.pose);
        let active = player.stop_all().start(node);
        if matches!(
            motion.pose,
            MotionPose::Idle | MotionPose::Run | MotionPose::Airborne
        ) {
            active.repeat();
        }
        playback.current = Some(motion.pose);
    }
}

pub(super) fn apply_character_look(
    time: Res<Time>,
    config: Res<ClientConfigStore>,
    mut players: Query<&mut CharacterAnimationPlayback>,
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

    for mut playback in &mut players {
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
        let adjustment = if playback.current == Some(MotionPose::Idle) {
            // Level the idle head at neutral aim. Keep the animated tilt of other poses.
            let yaw = if orbit_torso.is_some() {
                offset.x
            } else {
                animated.x + offset.x
            };
            (Vec2::new(yaw, offset.y).clamp(lower, upper) - animated).clamp(lower, upper)
        } else {
            offset
        };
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
