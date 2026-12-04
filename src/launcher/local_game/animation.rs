use bevy::{
    animation::{AnimatedBy, AnimationTargetId},
    gltf::Gltf,
    prelude::*,
    world_serialization::{WorldAsset, WorldInstanceReady},
};
use roundo_creature::{BodyOrientation, GroundJumped, KinematicVelocity, LocomotionState};
use roundo_infrastructure::user_config::ClientCharacterAnimationConfig;
use std::collections::HashSet;

use super::LocalCharacter;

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
        names: &ClientCharacterAnimationConfig,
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
        let targets: HashSet<_> = scene
            .world
            .iter_entities()
            .filter(|entity| {
                entity
                    .get::<AnimatedBy>()
                    .is_some_and(|owner| owner.0 == player.id())
            })
            .filter_map(|entity| entity.get::<AnimationTargetId>().copied())
            .collect();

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
        })
    }
}

#[derive(Component)]
pub(super) struct CharacterAnimationPlayback {
    character: Entity,
    nodes: MotionNodes,
    current: Option<MotionPose>,
}

pub(super) fn bind_character_animation(
    ready: On<WorldInstanceReady>,
    mut commands: Commands,
    models: Query<(&ChildOf, &CharacterAnimationGraph)>,
    children: Query<&Children>,
    players: Query<(), With<AnimationPlayer>>,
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
    commands.entity(player).insert((
        AnimationGraphHandle(animation.handle.clone()),
        CharacterAnimationPlayback {
            character: body.parent(),
            nodes: animation.nodes,
            current: None,
        },
    ));
}

pub(super) fn play_character_motion(
    mut characters: Query<&mut CharacterAnimationMotion>,
    mut players: Query<(&mut AnimationPlayer, &mut CharacterAnimationPlayback)>,
) {
    for (mut player, mut playback) in &mut players {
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
