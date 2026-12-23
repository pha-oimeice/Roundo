use bevy::{
    animation::{AnimatedBy, AnimationTargetId},
    ecs::system::SystemParam,
    gltf::Gltf,
    prelude::*,
    world_serialization::WorldAsset,
};
use roundo_creature::{
    AabbDimensions, BodyOrientation, Crouch, DashEnded, DashStarted, GazeOrientation,
    GroundActionFrame, GroundActions, KinematicVelocity, LocomotionState,
};
use roundo_infrastructure::user_config::{
    ClientCharacterAnimationConfig, ClientCharacterSettingsConfig, ClientHeadLookConfig,
};
use std::{collections::BTreeSet, f32::consts::FRAC_PI_2, sync::Arc, time::Duration};

mod pose;
use pose::{LocomotionPose, PoseBlend, PoseGraph};

use super::{
    LocalCharacter, LocalControl,
    model::AvatarModelSelection,
    view::{LocalView, head_look_bounds, look_angles, look_response},
};
use crate::launcher::config_store::ClientConfigStore;

#[derive(Clone, Copy)]
enum SustainedPose {
    Idle,
    Walk,
    Airborne,
    CrouchIdle,
    CrouchMove,
}

#[derive(Clone, Copy)]
enum MotionPose {
    Sustained(SustainedPose),
    JumpWindup,
    Land,
}

impl Default for MotionPose {
    fn default() -> Self {
        Self::Sustained(SustainedPose::Airborne)
    }
}

impl MotionPose {
    fn sample(
        locomotion: LocomotionState,
        scheduled: Option<GroundActionFrame>,
        moving: bool,
        crouched: bool,
    ) -> Self {
        // Re-select sustained poses from committed motion on every sample, not from clip time.
        if crouched {
            let pose = if locomotion == LocomotionState::Grounded && moving {
                SustainedPose::CrouchMove
            } else {
                SustainedPose::CrouchIdle
            };
            return Self::Sustained(pose);
        }
        match (locomotion, scheduled) {
            (LocomotionState::Floating | LocomotionState::Hovering, _) => {
                Self::Sustained(SustainedPose::Airborne)
            }
            (LocomotionState::Grounded, Some(GroundActionFrame::JumpWindup)) => Self::JumpWindup,
            (LocomotionState::Grounded, Some(GroundActionFrame::LandRecovery)) => Self::Land,
            (LocomotionState::Grounded, None | Some(GroundActionFrame::JumpTakeoff)) => {
                Self::Sustained(if moving {
                    SustainedPose::Walk
                } else {
                    SustainedPose::Idle
                })
            }
        }
    }
}

#[derive(Component, Default)]
pub(super) struct CharacterAnimationMotion {
    pose: MotionPose,
    plane_velocity: Vec2,
    world_to_body: Quat,
    pending_dash: Option<(Dir3, Duration)>,
    dash_in_progress: bool,
    pub(super) additional_actions: BTreeSet<String>,
}

impl CharacterAnimationMotion {
    fn locomotion_pose<'a>(
        &self,
        facing: Quat,
        config: &'a ClientCharacterAnimationConfig,
    ) -> LocomotionPose<'a> {
        let action = match self.pose {
            MotionPose::Sustained(SustainedPose::Idle) => return LocomotionPose::Idle,
            MotionPose::Sustained(SustainedPose::Walk) => {
                return LocomotionPose::Walk(self.ground_direction(facing));
            }
            MotionPose::Sustained(SustainedPose::Airborne) => &config.airborne,
            MotionPose::Sustained(SustainedPose::CrouchIdle) => &config.crouch_idle,
            MotionPose::Sustained(SustainedPose::CrouchMove) => &config.crouch_move,
            MotionPose::JumpWindup => &config.jump_start,
            MotionPose::Land => &config.land,
        };
        LocomotionPose::Action(action)
    }

    fn ground_direction(&self, facing: Quat) -> Vec2 {
        let to_body = self.world_to_body * facing;
        let turn_right = |axis: Vec2| Vec2::new(-axis.y, axis.x);
        let forward = (to_body * Vec3::NEG_Z).xz();
        let forward = if forward.length_squared() > f32::EPSILON {
            forward.normalize()
        } else {
            // If the torso faces along the plane normal, use its right axis instead.
            -turn_right((to_body * Vec3::X).xz().normalize())
        };
        let right = turn_right(forward);
        let direction = self.plane_velocity.normalize();
        Vec2::new(direction.dot(right), direction.dot(forward))
    }
}

pub(super) fn on_dash(dash: On<DashStarted>, mut characters: Query<&mut CharacterAnimationMotion>) {
    if let Ok(mut motion) = characters.get_mut(dash.entity) {
        motion.pending_dash = Some((dash.direction, dash.duration));
        motion.dash_in_progress = true;
    }
}

pub(super) fn on_dash_end(
    dash: On<DashEnded>,
    mut characters: Query<&mut CharacterAnimationMotion>,
) {
    if let Ok(mut motion) = characters.get_mut(dash.entity) {
        motion.pending_dash = None;
        motion.dash_in_progress = false;
    }
}

pub(super) fn sample_character_motion(
    mut characters: Query<
        (
            &LocomotionState,
            &GroundActions,
            &KinematicVelocity,
            &BodyOrientation,
            &Crouch,
            &mut CharacterAnimationMotion,
        ),
        With<LocalCharacter>,
    >,
) {
    for (locomotion, actions, velocity, orientation, crouch, mut motion) in &mut characters {
        // The solver supplies the velocity and locomotion plane; torso yaw is visual only.
        let world_to_body = orientation.0.inverse();
        let plane_velocity = (world_to_body * velocity.0).xz();
        motion.world_to_body = world_to_body;
        motion.plane_velocity = plane_velocity;
        motion.pose = MotionPose::sample(
            *locomotion,
            actions.scheduled_frame(),
            plane_velocity.length_squared() > f32::EPSILON,
            crouch.active,
        );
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

#[derive(Component)]
pub(super) struct CharacterAnimationPlayback {
    character: Entity,
    model: Entity,
    head: Entity,
    graph: Arc<PoseGraph>,
    blend: PoseBlend,
    look: HeadLookState,
    one_shot: Option<OneShot>,
    crouched: bool,
    height_scale: f32,
}

struct OneShot {
    node: AnimationNodeIndex,
    kind: OneShotKind,
}

enum OneShotKind {
    Preview { normalized_crouch: bool },
    Dash { facing: Quat, duration: Duration },
}

impl CharacterAnimationPlayback {
    fn start_one_shot(
        &mut self,
        player: &mut AnimationPlayer,
        action: &str,
        kind: OneShotKind,
    ) -> Result<(), String> {
        let duration = match kind {
            OneShotKind::Preview { .. } => None,
            OneShotKind::Dash { duration, .. } => Some(duration.as_secs_f32()),
        };
        let node = self.graph.play_once(player, action, duration)?;
        self.one_shot = Some(OneShot { node, kind });
        self.blend = PoseBlend::default();
        Ok(())
    }
}

#[derive(SystemParam)]
pub(in crate::launcher) struct AvatarAnimationPreview<'w, 's> {
    selection: Res<'w, AvatarModelSelection>,
    config: Res<'w, ClientConfigStore>,
    players: Query<
        'w,
        's,
        (
            &'static mut AnimationPlayer,
            &'static mut CharacterAnimationPlayback,
        ),
    >,
}

impl AvatarAnimationPreview<'_, '_> {
    pub(in crate::launcher) fn play_once(&mut self, action: &str) -> Result<(), String> {
        let active = self
            .selection
            .active
            .as_ref()
            .ok_or("The local avatar is not ready.")?;
        let (mut player, mut playback) = self
            .players
            .get_mut(active.player)
            .map_err(|_| "The active avatar has no bound animation player.")?;
        let animations = &self.config.settings().character.animations;
        let normalized_crouch =
            action == animations.crouch_idle || action == animations.crouch_move;
        playback.start_one_shot(
            &mut player,
            action,
            OneShotKind::Preview { normalized_crouch },
        )
    }
}

#[derive(Default)]
struct HeadLookState {
    facing: Option<Quat>,
    offset: Vec2,
    orbit: bool,
    uncorrected_head: Option<Quat>,
}

impl HeadLookState {
    fn sample(
        &mut self,
        gaze: Quat,
        orbit_torso: Option<Quat>,
        settings: &ClientHeadLookConfig,
        delta: f32,
    ) -> Quat {
        let (lower, upper) = head_look_bounds(settings);
        let gaze_forward = gaze * Vec3::NEG_Z;
        let (facing, offset) = if let Some(torso) = orbit_torso {
            // The fixed input step already scaled and bounded the orbit gaze.
            let offset = look_angles(torso.inverse() * gaze_forward).clamp(lower, upper);
            (torso, offset)
        } else {
            let goal = Quat::from_rotation_y(look_angles(gaze_forward).x);
            let body_response = look_response(delta, settings.body_follow_seconds);
            let facing = self.facing.map_or(goal, |previous| {
                previous.slerp(goal, body_response).normalize()
            });
            let offset = look_angles(facing.inverse() * gaze_forward) * settings.follow_fraction;
            let head_response = look_response(delta, settings.head_follow_seconds);
            (
                facing,
                self.offset.lerp(offset.clamp(lower, upper), head_response),
            )
        };
        self.facing = Some(facing);
        self.offset = offset;
        self.orbit = orbit_torso.is_some();
        facing
    }
}

pub(super) fn bind_character_animation(
    ready: On<roundo_rendering::AvatarVisualReady>,
    mut commands: Commands,
    mut selection: ResMut<AvatarModelSelection>,
    models: Query<(&ChildOf, &CharacterAnimationGraph)>,
    children: Query<&Children>,
    players: Query<(), With<AnimationPlayer>>,
    targets: Query<(&AnimationTargetId, &AnimatedBy)>,
) {
    let binding = (|| -> Result<Entity, String> {
        ready.result.clone()?;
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
                blend: PoseBlend::default(),
                look: HeadLookState::default(),
                one_shot: None,
                crouched: false,
                height_scale: 1.0,
            },
        ));
        Ok(player)
    })();
    selection.finish(ready.entity, binding, &mut commands);
}

pub(super) fn play_character_motion(
    time: Res<Time>,
    config: Res<ClientConfigStore>,
    control: Res<LocalControl>,
    view: Option<Single<(&ChildOf, &LocalView)>>,
    mut characters: Query<
        (
            &mut CharacterAnimationMotion,
            &GazeOrientation,
            &Crouch,
            &AabbDimensions,
        ),
        With<LocalCharacter>,
    >,
    mut players: Query<(&mut AnimationPlayer, &mut CharacterAnimationPlayback)>,
    mut bones: Query<&mut Transform>,
) -> bevy::ecs::error::Result {
    let character_settings = &config.settings().character;
    let settings = &character_settings.animations;
    let view = view.map(|view| view.into_inner());
    let delta = time.delta_secs();
    for (mut player, mut playback) in &mut players {
        let playback = &mut *playback;
        let (mut motion, gaze, crouch, aabb) = characters
            .get_mut(playback.character)
            .expect("local animation player has a live character");
        playback.height_scale = aabb.size().y / crouch.standing.size().y;
        let orbit_torso = view
            .filter(|(owner, _)| owner.parent() == playback.character)
            .and_then(|(_, view)| view.orbit_torso());
        // Blend relative to the same torso heading applied to the model this frame.
        let facing =
            playback
                .look
                .sample(gaze.0, orbit_torso, &character_settings.head_look, delta);
        if let Some(base) = playback.look.uncorrected_head.take() {
            bones
                .get_mut(playback.head)
                .expect("bound head joint has a transform")
                .rotation = base;
        }
        if let Some((direction, duration)) = motion.pending_dash.take()
            && *control == LocalControl::Playing
        {
            let facing = Quat::from_rotation_y(look_angles(*direction).x);
            playback.start_one_shot(
                &mut player,
                &settings.dash,
                OneShotKind::Dash { facing, duration },
            )?;
        }
        let mut resume_from_one_shot = false;
        if let Some(shot) = &playback.one_shot {
            match shot.kind {
                OneShotKind::Preview { normalized_crouch }
                    if control.game_menu_open()
                        && !player
                            .animation(shot.node)
                            .expect("preview animation is playing")
                            .is_finished() =>
                {
                    if normalized_crouch {
                        playback.height_scale = character_settings.crouch.height;
                    }
                    continue;
                }
                OneShotKind::Dash { facing, .. }
                    if *control == LocalControl::Playing && motion.dash_in_progress =>
                {
                    playback.look.facing = Some(facing);
                    continue;
                }
                _ => {}
            }
            player.stop_all();
            playback.one_shot = None;
            resume_from_one_shot = true;
        }
        let crouched = matches!(
            motion.pose,
            MotionPose::Sustained(SustainedPose::CrouchIdle | SustainedPose::CrouchMove)
        );
        let crouch_changed = playback.crouched != crouched;
        if crouch_changed {
            // Discard the taller pose on entry; it cannot blend under the low ceiling.
            player.stop_all();
            playback.blend = PoseBlend::default();
            playback.crouched = crouched;
        }
        if crouched {
            // The authored crouch clips are normalized to a one-unit envelope.
            playback.height_scale = aabb.size().y;
        }
        let selection = playback.graph.select(
            motion.locomotion_pose(facing, settings),
            &motion.additional_actions,
        )?;
        playback.blend.update(
            &playback.graph,
            &mut player,
            selection,
            delta,
            settings.transition_seconds,
            crouched && (crouch_changed || resume_from_one_shot),
        );
    }
    Ok(())
}

pub(super) fn apply_character_look(
    config: Res<ClientConfigStore>,
    mut players: Query<(&AnimationPlayer, &mut CharacterAnimationPlayback)>,
    hierarchy: Query<&ChildOf>,
    mut transforms: ParamSet<(TransformHelper, Query<&mut Transform>)>,
) {
    let settings = &config.settings().character.head_look;
    let forward = Vec3::from_array(settings.head_forward).normalize();
    let (lower, upper) = head_look_bounds(settings);

    for (player, mut playback) in &mut players {
        let Some(facing) = playback.look.facing else {
            // A freshly instantiated avatar may not have sampled its look yet.
            continue;
        };
        let offset = playback.look.offset;
        let parent = |entity| {
            hierarchy
                .get(entity)
                .expect("bound rig entity has a parent")
                .parent()
        };
        let (body_rotation, head_parent_in_model) = {
            let helpers = transforms.p0();
            let world = |entity| {
                helpers
                    .compute_global_transform(entity)
                    .expect("bound rig has a complete transform hierarchy")
            };
            let head_parent_in_model =
                (playback.one_shot.is_none() && !playback.crouched).then(|| {
                    world(parent(playback.head))
                        .reparented_to(&world(playback.model))
                        .rotation
                        .normalize()
                });
            (
                world(parent(playback.model)).rotation().normalize(),
                head_parent_in_model,
            )
        };
        let mut poses = transforms.p1();
        let mut model = poses
            .get_mut(playback.model)
            .expect("bound model transform");

        // Change the visual root, without rotating or scaling the execution body's collider.
        model.rotation = (body_rotation.inverse() * facing).normalize();
        model.scale.y = playback.height_scale;
        let Some(parent_in_model) = head_parent_in_model else {
            continue;
        };
        let mut head = poses
            .get_mut(playback.head)
            .expect("bound head joint transform");
        let animated = look_angles(parent_in_model * head.rotation * forward);
        // Level the head in proportion to its own default-pose contribution.
        let idle_weight = player
            .animation(playback.graph.head_idle)
            .map_or(0.0, |idle| idle.weight());
        let idle_yaw = if playback.look.orbit {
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
