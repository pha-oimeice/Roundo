use avian3d::prelude::PhysicsPlugins;
use bevy::{
    app::AnimationSystems,
    camera::CameraUpdateSystems,
    input::InputSystems,
    math::Affine3A,
    prelude::*,
    transform::TransformSystems,
    ui::IsDefaultUiCamera,
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};
use bevy_enhanced_input::prelude::*;
use roundo_contracts::PlayerId;
use roundo_controller::ControllerLifecyclePlugin;
use roundo_creature::{
    CommittedActions, ContactTolerance, CreatureMotionPlugin, CreatureMotionSet, CreaturePrototype,
    Crouch, Dash, EnvironmentSample, GroundActions, GroundLocomotion, KinematicVelocity,
    LocalMovementView, LocomotionState,
};
use roundo_infrastructure::{
    dsa::algorithm::pcg::{infinite_spheres::InfiniteSphereGenerator, maze::MazeGenerator},
    user_config::{CharacterActionConfig, LauncherEntryId, LocalTerrainAlgorithm},
};
use roundo_inventory::InventoryPlugin;
use roundo_local_coordinate::{
    CHUNK_EDGE_LENGTH, CoordinateIncarnation, DEFAULT_PCG_LOCAL_COORDINATE_ID,
    LocalCoordinateServerPlugin, LocalCoordinateServerSet, LocalPhysicsDemands, PcgLocalCoordinate,
    PcgRenderView, PhysicsDemandBudget, PhysicsDemandId, PhysicsDemandRegion,
    PhysicsRegionReadiness, StaticChunkBarrierSync, SuperflatGenerator, VoxelEditBudget,
    WorldInteractionBudgetError, WorldInteractionPlugin, WorldInteractionRuntimeBudgets,
};
use roundo_player::{PlayerRegistry, spawn_player};
use roundo_rendering::{DebugCamera, LocalCreatureDebugVisual};
use uuid::Uuid;

use super::{
    config_store::ClientConfigStore,
    local_input::{
        LocalCharacter, LocalIntent, sample_actions, spawn_character_actions,
        sync_configured_bindings,
    },
};

mod action_debug;
mod animation;
mod detached_camera;
mod item_space_view;
mod model;
pub(super) mod player_inventory;
mod view;
pub(super) use animation::AvatarAnimationPreview;
use animation::{
    CharacterAnimationMotion, apply_character_look, on_dash, on_dash_end, play_character_motion,
    sample_character_motion,
};
use detached_camera::DetachedCameraPlugin;
pub(super) use detached_camera::attach_detached_camera;
use item_space_view::ItemSpaceViewPlugin;
pub(super) use item_space_view::{FactoryManagerMode, enter_item_space, exit_item_space};
pub(super) use model::AvatarModelSelection;
use model::{CharacterModelAssets, begin_avatar_session, prepare_avatar_switch};
pub(super) use view::LocalView;
use view::{LocalCameraFraming, on_crouch_top_shifted, project_intent, sample_orbit, sync_view};

pub(super) struct LocalGamePlugin;

#[derive(Resource)]
struct LocalActionSettings(CharacterActionConfig);

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, States)]
pub(super) enum LocalScreen {
    #[default]
    Launcher,
    Game,
    Editor,
}

#[derive(Resource, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum LocalControl {
    #[default]
    Loading,
    Playing,
    PauseMenu,
    GameMenu {
        inventory_open: bool,
    },
    Inventory,
    FactoryManager,
    FactoryMenu,
}

impl LocalControl {
    pub(super) fn game_menu_open(self) -> bool {
        matches!(self, Self::GameMenu { .. })
    }

    pub(super) fn inventory_open(self) -> bool {
        matches!(
            self,
            Self::Inventory
                | Self::GameMenu {
                    inventory_open: true
                }
        )
    }
}

#[derive(Resource)]
pub(super) struct LocalPlayer {
    pub(super) id: PlayerId,
}

pub(super) enum LocalLogin {
    Profile { id: LauncherEntryId, name: String },
    Root,
}

const LOCAL_ROOT_UUID: Uuid = Uuid::nil();
const LOCAL_ROOT_NAME: &str = "root";

#[derive(Resource)]
pub(super) struct LocalSpawnError(pub(super) String);

#[derive(Resource, Default)]
struct LocalTerrain {
    root: Option<Entity>,
    interest: Option<TerrainInterest>,
    motion_sweep: Option<PhysicsDemandRegion>,
    ready_for_motion: bool,
}

struct TerrainInterest {
    coordinate: CoordinateIncarnation,
    demand: PhysicsDemandId,
    requested: PhysicsDemandRegion,
}

// Prefetch one neighboring chunk in every direction around the character.
const CHUNK_MARGIN: i32 = 1;
const REGION_CAPACITY: usize = (2 * CHUNK_MARGIN + 1).pow(3) as usize;

impl Plugin for LocalGamePlugin {
    fn build(&self, app: &mut App) {
        let physics =
            PhysicsDemandBudget::new(1, REGION_CAPACITY, REGION_CAPACITY, REGION_CAPACITY)
                .expect("one local terrain region");
        // No edit consumer is installed by the local host.
        let edits = VoxelEditBudget::new(1, 1).expect("nonzero runtime edit limits");
        let actions = CharacterActionConfig::load(&super::bundled_assets_root())
            .unwrap_or_else(|error| panic!("{error}"));
        app.insert_resource(LocalActionSettings(actions))
            .init_resource::<action_debug::ActionFrameMaterials>()
            .init_state::<LocalScreen>()
            .init_resource::<LocalControl>()
            .init_resource::<LocalTerrain>()
            .add_plugins((
                PhysicsPlugins::default(),
                InventoryPlugin,
                CreatureMotionPlugin,
                ControllerLifecyclePlugin,
                LocalCoordinateServerPlugin::without_startup_coordinates(),
                WorldInteractionPlugin::new(WorldInteractionRuntimeBudgets::new(edits, physics)),
                EnhancedInputPlugin,
                DetachedCameraPlugin,
                ItemSpaceViewPlugin,
            ))
            .add_input_context::<LocalCharacter>()
            .add_systems(
                OnEnter(LocalScreen::Game),
                (start_local_terrain, begin_avatar_session),
            )
            .add_systems(
                OnExit(LocalScreen::Game),
                (stop_local_player, stop_local_game),
            )
            .add_systems(
                PreUpdate,
                (
                    sync_configured_bindings.after(InputSystems).before(EnhancedInputSystems::Update),
                    sync_capture,
                ),
            )
            .add_systems(
                PreUpdate,
                (
                    sync_character_context
                        .after(InputSystems)
                        .before(EnhancedInputSystems::Update),
                    sample_actions
                        .after(EnhancedInputSystems::Apply)
                        .after(sync_capture),
                    sample_orbit.after(sample_actions),
                )
                    .run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(
                Update,
                (
                    follow_terrain,
                    activate_local_character,
                    finish_local_activation,
                    prepare_avatar_switch,
                )
                    .chain()
                    .before(LocalCoordinateServerSet::Prepare)
                    .run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(
                FixedUpdate,
                (
                    check_motion_region.before(StaticChunkBarrierSync),
                    (verify_motion_coverage, project_intent)
                        .chain()
                        .after(StaticChunkBarrierSync)
                        .before(CreatureMotionSet),
                    sample_character_motion
                        .after(CreatureMotionSet)
                        .run_if(|terrain: Res<LocalTerrain>| terrain.ready_for_motion),
                )
                    .run_if(in_state(LocalScreen::Game)),
            )
            .configure_sets(
                FixedUpdate,
                CreatureMotionSet.run_if(|terrain: Res<LocalTerrain>| terrain.ready_for_motion),
            )
            .add_systems(
                PostUpdate,
                (
                    action_debug::sync_action_frame_tint.before(bevy::asset::AssetEventSystems),
                    sync_view
                        .after(CameraUpdateSystems)
                        .before(TransformSystems::Propagate),
                    play_character_motion.before(AnimationSystems),
                    apply_character_look
                        .after(AnimationSystems)
                        .after(sync_view)
                        .before(TransformSystems::Propagate),
                ),
            );
        player_inventory::install_player_items(app);
    }
}

pub(super) fn install_save_terrain(
    world: &mut World,
    save_id: LauncherEntryId,
    algorithm: LocalTerrainAlgorithm,
) {
    assert!(world.resource::<LocalTerrain>().root.is_none());
    // Use persisted save identity, not the runtime coordinate or player identity.
    let seed = || {
        let (high, low) = Uuid::from(save_id).as_u64_pair();
        high ^ low
    };
    let id = DEFAULT_PCG_LOCAL_COORDINATE_ID;
    let coordinate = match algorithm {
        LocalTerrainAlgorithm::Superflat => {
            PcgLocalCoordinate::new(id, SuperflatGenerator::default())
        }
        LocalTerrainAlgorithm::InfiniteSpheres => {
            PcgLocalCoordinate::new(id, InfiniteSphereGenerator::new(seed()))
        }
        LocalTerrainAlgorithm::Maze => {
            // Keep the finite maze within one Chunk. A maze's width must be odd.
            let radius = (CHUNK_EDGE_LENGTH as i16 - 1) / 2;
            PcgLocalCoordinate::new(id, MazeGenerator::new(seed(), radius))
        }
    };
    let entity = world.spawn(coordinate.into_static_bundle()).id();
    world.resource_mut::<LocalTerrain>().root = Some(entity);
}

pub(super) fn start_local_player(
    world: &mut World,
    save_id: LauncherEntryId,
    login: LocalLogin,
) -> Result<(), String> {
    let (uuid, name) = match login {
        LocalLogin::Profile { id, name } => (Uuid::from(id), name),
        LocalLogin::Root => (LOCAL_ROOT_UUID, LOCAL_ROOT_NAME.to_owned()),
    };
    let issuer = player_inventory::reserve_dummy_ids()?;
    load_saved_player_data(save_id, uuid);
    let id = spawn_player(world, name)
        .map_err(|error| format!("Cannot allocate a local Player: {error:?}"))?;
    let owner = world
        .resource::<PlayerRegistry>()
        .player_entity(id)
        .expect("the new player is registered");
    if let Err(error) = player_inventory::create_player_inventory(world, id, owner, issuer) {
        world.despawn(owner);
        world.flush();
        return Err(format!("Cannot create the local Player inventory: {error}"));
    }
    world.insert_resource(LocalPlayer { id });
    Ok(())
}

fn load_saved_player_data(_save_id: LauncherEntryId, _player_uuid: Uuid) {
    // Intentionally empty until save-backed player storage exists.
}

fn stop_local_player(world: &mut World) {
    let player = world
        .remove_resource::<LocalPlayer>()
        .expect("active local player");
    if let Some(entity) = world.resource::<PlayerRegistry>().player_entity(player.id) {
        player_inventory::retire_player_inventory(world, entity);
        // Despawning unregisters the Player, releases controls, and removes the avatar and camera.
        world.despawn(entity);
        world.flush();
    }
}

fn spawn_position() -> Vec3 {
    // Horizontal center of the origin voxel, one unit above its top surface.
    Vec3::new(0.5, SuperflatGenerator::default().height as f32 + 2.0, 0.5)
}

fn local_bounds(local_from_world: Affine3A, center: Vec3, half: Vec3) -> (Vec3, Vec3) {
    let local_half = (local_from_world.matrix3.x_axis * half.x).abs()
        + (local_from_world.matrix3.y_axis * half.y).abs()
        + (local_from_world.matrix3.z_axis * half.z).abs();
    let center = local_from_world.transform_point3(center);
    (
        center - Vec3::from(local_half),
        center + Vec3::from(local_half),
    )
}

fn terrain_chunk(position: Vec3) -> IVec3 {
    (position / CHUNK_EDGE_LENGTH as f32).floor().as_ivec3()
}

fn buffered_chunk_bounds(position: Vec3) -> (IVec3, IVec3) {
    let center = terrain_chunk(position);
    let margin = IVec3::splat(CHUNK_MARGIN);
    (center - margin, center + margin)
}

fn terrain_view(coordinate: CoordinateIncarnation, position: Vec3, radius: f32) -> PcgRenderView {
    // Replan the volume when the observer changes chunks, not on sub-voxel motion.
    let center = (terrain_chunk(position).as_vec3() + Vec3::splat(0.5)) * CHUNK_EDGE_LENGTH as f32;
    PcgRenderView::spherical(coordinate, center, radius)
        .expect("local terrain view has a valid origin and configured radius")
}

fn start_local_terrain(
    mut commands: Commands,
    config: Res<ClientConfigStore>,
    mut demands: LocalPhysicsDemands,
    mut terrain: ResMut<LocalTerrain>,
) {
    let root = terrain.root.expect("installed save terrain");
    let coordinate = demands
        .bind_coordinate(root)
        .expect("local terrain coordinate");
    let position = spawn_position();
    let (minimum, maximum) = buffered_chunk_bounds(position);
    let requested = demands
        .budgets()
        .expect("local terrain demand runtime is installed")
        .physics_demands()
        .region(minimum, maximum)
        .expect("buffered local terrain fits its demand budget");
    let demand = demands
        .register(coordinate, requested)
        .expect("local terrain demand");
    commands.entity(root).insert(terrain_view(
        coordinate,
        position,
        config.settings().world.chunk_view_distance,
    ));
    terrain.interest = Some(TerrainInterest {
        coordinate,
        demand,
        requested,
    });
}

fn follow_terrain(
    character: Option<Single<&Transform, With<LocalCharacter>>>,
    config: Res<ClientConfigStore>,
    terrain: Res<LocalTerrain>,
    mut views: Query<(&mut PcgRenderView, &GlobalTransform)>,
) {
    let interest = terrain
        .interest
        .as_ref()
        .expect("an active local terrain demand");
    let (mut view, root) = views
        .get_mut(interest.coordinate.entity())
        .expect("an active local terrain render view");
    let position = character.map_or_else(spawn_position, |character| {
        root.affine()
            .inverse()
            .transform_point3(character.translation)
    });
    view.set_if_neq(terrain_view(
        interest.coordinate,
        position,
        config.settings().world.chunk_view_distance,
    ));
}

fn activate_local_character(
    mut commands: Commands,
    control: Res<LocalControl>,
    config: Res<ClientConfigStore>,
    action_settings: Res<LocalActionSettings>,
    player: Res<LocalPlayer>,
    registry: Res<PlayerRegistry>,
    terrain: Res<LocalTerrain>,
    demands: LocalPhysicsDemands,
    roots: Query<&GlobalTransform, With<PcgLocalCoordinate>>,
    spawn_error: Option<Res<LocalSpawnError>>,
    mut avatars: ResMut<AvatarModelSelection>,
    mut assets: CharacterModelAssets,
) {
    if *control != LocalControl::Loading || spawn_error.is_some() || avatars.active.is_some() {
        return;
    }
    let interest = terrain.interest.as_ref().expect("loading local terrain");
    let root = roots
        .get(interest.coordinate.entity())
        .expect("live local terrain transform");
    let position = root.transform_point(spawn_position());
    let prototype = CreaturePrototype::default();
    let crouch_height = config.settings().character.crouch.height;
    let crouch = match Crouch::new(prototype.aabb, crouch_height) {
        Ok(crouch) if crouch_height > prototype.contact_tolerance => crouch,
        _ => {
            let message = format!(
                "Crouch height {crouch_height} must be above the contact tolerance {} and below the standing height {}.",
                prototype.contact_tolerance,
                prototype.aabb.size().y,
            );
            error!("{message}");
            commands.insert_resource(LocalSpawnError(message));
            return;
        }
    };
    let (minimum, maximum) = local_bounds(
        root.affine().inverse(),
        prototype.aabb.center_at(position),
        prototype.aabb.half_extents(),
    );
    let minimum = minimum.floor().as_ivec3();
    let maximum = maximum.ceil().as_ivec3() - IVec3::ONE;
    let spawn_region = demands
        .budgets()
        .expect("local terrain runtime")
        .physics_demands()
        .region(
            terrain_chunk(minimum.as_vec3()),
            terrain_chunk(maximum.as_vec3()),
        )
        .expect("spawn body fits within the local terrain budget");
    if demands
        .readiness(interest.coordinate, spawn_region)
        .expect("live local terrain")
        != PhysicsRegionReadiness::Ready
    {
        return;
    }
    if !demands
        .voxel_box_clear(interest.demand, minimum, maximum)
        .expect("spawn lies inside the loaded physics demand")
    {
        error!("Local terrain blocks the configured spawn position {position}");
        commands.insert_resource(LocalSpawnError(
            "Terrain blocks the player spawn position.".into(),
        ));
        return;
    }
    let model = match assets.prepare(&mut avatars) {
        Ok(Some(ready)) => ready,
        Ok(None) => return,
        Err(message) => {
            error!("{message}");
            commands.insert_resource(LocalSpawnError(message));
            return;
        }
    };

    let character = registry
        .player_entity(player.id)
        .expect("active local player");
    let actions = &action_settings.0;
    let dash = Dash::new(
        actions.dash_distance_per_tick,
        actions.dash_windup_ticks,
        actions.dash_active_ticks,
        actions.dash_recovery_ticks,
    )
    .expect("validated local dash settings");
    commands
        .entity(character)
        .insert((
            Name::new("Local Character"),
            LocalCharacter,
            LocalIntent::default(),
            LocalMovementView::default(),
            LocalCreatureDebugVisual::default(),
            CommittedActions::default(),
            CharacterAnimationMotion::default(),
            crouch,
            dash,
            GroundActions::new(actions.jump_windup_ticks, actions.land_recovery_ticks),
            ContextActivity::<LocalCharacter>::INACTIVE,
            prototype.materialize(position, EnvironmentSample::default()),
        ))
        .observe(on_dash)
        .observe(on_dash_end)
        .observe(on_crouch_top_shifted);
    spawn_character_actions(&mut commands, character);
    avatars.stage(&mut commands, character, Transform::IDENTITY, model);
    commands.spawn((
        Name::new("Local Player View"),
        LocalView::default(),
        LocalCameraFraming(prototype.aabb),
        Camera3d::default(),
        Camera {
            is_active: false,
            ..Default::default()
        },
        ChildOf(character),
    ));
}

fn finish_local_activation(
    mut commands: Commands,
    mut control: ResMut<LocalControl>,
    avatars: Res<AvatarModelSelection>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut debug: Single<&mut Camera, With<DebugCamera>>,
    mut view: Single<(Entity, &mut Camera), (With<LocalView>, Without<DebugCamera>)>,
) {
    if *control != LocalControl::Loading || avatars.active.is_none() {
        return;
    }
    let (entity, camera) = &mut *view;
    camera.is_active = true;
    commands.entity(*entity).insert(IsDefaultUiCamera);
    debug.is_active = false;
    *control = if window.focused {
        LocalControl::Playing
    } else {
        LocalControl::PauseMenu
    };
}

fn sync_character_context(
    mut commands: Commands,
    control: Res<LocalControl>,
    character: Option<Single<(Entity, &ContextActivity<LocalCharacter>)>>,
) {
    let Some(character) = character else { return };
    let (entity, activity) = character.into_inner();
    let captured = *control == LocalControl::Playing;
    if **activity != captured {
        commands
            .entity(entity)
            .insert(ContextActivity::<LocalCharacter>::new(captured));
    }
}

pub(super) fn sync_capture(
    cursor: Single<(&mut CursorOptions, &Window), With<PrimaryWindow>>,
    screen: Res<State<LocalScreen>>,
    control: Res<LocalControl>,
    character: Query<(), With<LocalCharacter>>,
) {
    if *screen.get() == LocalScreen::Editor
        || (*screen.get() == LocalScreen::Game && !character.is_empty())
    {
        let (mut cursor, window) = cursor.into_inner();
        let captured = window.focused
            && matches!(
                *control,
                LocalControl::Playing | LocalControl::FactoryManager
            );
        set_cursor(&mut cursor, captured);
    }
}

pub(super) fn set_cursor(cursor: &mut Mut<CursorOptions>, captured: bool) {
    let mode = if captured {
        CursorGrabMode::Locked
    } else {
        CursorGrabMode::None
    };
    if cursor.grab_mode != mode || cursor.visible == captured {
        cursor.visible = !captured;
        cursor.grab_mode = mode;
    }
}

fn check_motion_region(
    mut terrain: ResMut<LocalTerrain>,
    mut demands: LocalPhysicsDemands,
    roots: Query<&GlobalTransform, With<PcgLocalCoordinate>>,
    mut last_budget_error: Local<Option<WorldInteractionBudgetError>>,
    time: Res<Time<Fixed>>,
    character: Option<
        Single<
            (
                &Transform,
                &Crouch,
                &LocomotionState,
                &KinematicVelocity,
                &GroundLocomotion,
                &Dash,
                &EnvironmentSample,
                &ContactTolerance,
            ),
            With<LocalCharacter>,
        >,
    >,
) {
    terrain.motion_sweep = None;
    let Some(character) = character else {
        *last_budget_error = None;
        return;
    };
    let (pose, crouch, state, velocity, locomotion, dash, environment, tolerance) = *character;
    // Standing clearance and the same tick's motion must both be inside loaded terrain.
    let aabb = crouch.standing;
    let standing_feet = crouch.standing_foot_position(pose.translation, *state);
    let interest = terrain
        .interest
        .as_ref()
        .expect("active local terrain demand");
    let local_from_world = roots
        .get(interest.coordinate.entity())
        .expect("live local terrain transform")
        .affine()
        .inverse();
    let center = aabb.center_at(standing_feet);
    let sweep = locomotion
        .sweep_distance_bound(velocity.0, environment.gravity, time.delta_secs())
        .max(dash.sweep_distance_bound());
    let radius = aabb.half_extents() + Vec3::splat(sweep + tolerance.0);
    let budgets = demands
        .budgets()
        .expect("local terrain runtime")
        .physics_demands();
    let (sweep_min, sweep_max) = local_bounds(local_from_world, center, radius);
    let sweep = match budgets.region(terrain_chunk(sweep_min), terrain_chunk(sweep_max)) {
        Ok(sweep) => sweep,
        Err(error) => {
            if *last_budget_error != Some(error) {
                error!("Cannot load local motion sweep: {error:?}");
                *last_budget_error = Some(error);
            }
            return;
        }
    };
    *last_budget_error = None;
    let (minimum, maximum) =
        buffered_chunk_bounds(local_from_world.transform_point3(pose.translation));
    // The sweep takes priority when the demand cannot also fit the optional buffer.
    let requested = match budgets.region(minimum.min(sweep.minimum()), maximum.max(sweep.maximum()))
    {
        Ok(buffered) => buffered,
        Err(WorldInteractionBudgetError::RegionTooLarge) => sweep,
        Err(error) => panic!("invalid buffered local motion sweep: {error:?}"),
    };
    let interest = terrain
        .interest
        .as_mut()
        .expect("an active character has a terrain demand");
    if interest.requested != requested {
        demands
            .update(interest.demand, requested)
            .expect("live local terrain demand");
        interest.requested = requested;
    }
    terrain.motion_sweep = Some(sweep);
}

fn verify_motion_coverage(mut terrain: ResMut<LocalTerrain>, demands: LocalPhysicsDemands) {
    let covered = terrain.motion_sweep.is_some_and(|sweep| {
        let interest = terrain
            .interest
            .as_ref()
            .expect("active local terrain demand");
        demands
            .static_motion_covered(interest.demand, sweep)
            .expect("live static terrain collision coverage")
    });
    if !covered && terrain.motion_sweep.is_some() && terrain.ready_for_motion {
        error!("Local motion lost static terrain collision coverage");
    }
    terrain.ready_for_motion = covered;
}

fn stop_local_game(
    mut commands: Commands,
    mut terrain: ResMut<LocalTerrain>,
    mut demands: LocalPhysicsDemands,
    mut control: ResMut<LocalControl>,
    cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    mut debug: Single<&mut Camera, With<DebugCamera>>,
) {
    let interest = terrain
        .interest
        .take()
        .expect("an active local session owns a demand");
    demands
        .remove(interest.demand)
        .expect("live local terrain demand");
    let root = terrain.root.take().expect("installed save terrain");
    commands.entity(root).despawn();
    commands.remove_resource::<LocalSpawnError>();
    commands.remove_resource::<AvatarModelSelection>();
    terrain.motion_sweep = None;
    terrain.ready_for_motion = false;
    *control = LocalControl::Loading;
    set_cursor(&mut cursor.into_inner(), false);
    debug.is_active = true;
}
