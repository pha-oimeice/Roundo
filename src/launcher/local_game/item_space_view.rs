use bevy::{
    camera::{ClearColorConfig, visibility::RenderLayers},
    ecs::system::SystemState,
    gizmos::{GizmoAsset, retained::Gizmo},
    prelude::*,
    window::PrimaryWindow,
};
use bevy_enhanced_input::prelude::*;
use roundo_inventory::ItemId;
use roundo_items::ItemInstanceId;
use roundo_marionette::{
    ClientFunctionFrame, ClientMarionetteInputSettings, ClientPlayerController,
    MarionetteClientPlugin, MarionetteClientSet,
};

use super::{LocalControl, LocalScreen, LocalView, player_inventory::LocalInventory};
use crate::launcher::{
    config_store::ClientConfigStore,
    local_input::{DigitalInput, Function, LookInput},
};

const ITEM_SPACE_LAYER: usize = 1;

pub(super) struct ItemSpaceViewPlugin;

impl Plugin for ItemSpaceViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MarionetteClientPlugin)
            .add_input_context::<SpaceCamera>()
            .add_systems(
                Update,
                drive_visit
                    .before(MarionetteClientSet::Input)
                    .run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(OnExit(LocalScreen::Game), clear_camera_binding);
    }
}

#[derive(Component)]
struct SpaceVisit {
    main_view: Entity,
}

#[derive(Component)]
struct SpaceCamera;

pub(in crate::launcher) fn enter_item_space(
    world: &mut World,
    item: ItemId,
    instance: &ItemInstanceId,
) -> Result<(), String> {
    let return_to_game_menu = match *world.resource::<LocalControl>() {
        LocalControl::Inventory => false,
        LocalControl::GameMenu {
            inventory_open: true,
        } => true,
        _ => return Err("The item menu is no longer open".into()),
    };
    let space = SystemState::<LocalInventory>::new(world)
        .get_mut(world)
        .map_err(|err| err.to_string())?
        .item_space(item, instance)?;
    let [x, y, z, ..] = *space.axis_lengths(world).map_err(|err| err.to_string())? else {
        return Err("The free-camera view requires at least three axes".into());
    };
    // This debugger shows the XYZ section. Unshown coordinates stay at their
    // origin, including W for a four-dimensional item; the Space is unchanged.
    let edges = [x, y, z];
    let (main_view, mut camera) = world
        .query_filtered::<(Entity, &mut Camera), With<LocalView>>()
        .single_mut(world)
        .map_err(|err| err.to_string())?;
    if !camera.is_active {
        return Err("The local player camera is not active".into());
    }
    camera.is_active = false;

    let layer = RenderLayers::layer(ITEM_SPACE_LAYER);
    let root = world
        .spawn((
            SpaceVisit { main_view },
            DespawnOnExit(LocalScreen::Game),
            Transform::IDENTITY,
        ))
        .id();
    let grid = world
        .resource_mut::<Assets<GizmoAsset>>()
        .add(boundary_grid(edges));
    world.spawn((
        ChildOf(root),
        layer.clone(),
        Gizmo {
            handle: grid,
            ..Default::default()
        },
    ));
    let center = Vec3::from_array(edges.map(|length| length as f32 * 0.5));
    let camera = world
        .spawn((
            Name::new("Item Space Camera"),
            SpaceCamera,
            ChildOf(root),
            layer,
            Camera3d::default(),
            Camera {
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..Default::default()
            },
            Transform::IDENTITY.looking_at(center, Vec3::Y),
        ))
        .id();
    let mut commands = world.commands();
    for function in [
        Function::Left,
        Function::Right,
        Function::Forward,
        Function::Backward,
        Function::DetachedUp,
        Function::DetachedDown,
    ] {
        commands.spawn((
            function,
            Action::<DigitalInput>::new(),
            ActionOf::<SpaceCamera>::new(camera),
        ));
    }
    commands.spawn((
        Function::Look,
        Action::<LookInput>::new(),
        ActionOf::<SpaceCamera>::new(camera),
    ));
    world
        .resource_mut::<ClientPlayerController>()
        .bind_camera(camera);
    *world.resource_mut::<LocalControl>() = LocalControl::ItemSpace {
        return_to_game_menu,
    };
    Ok(())
}

fn boundary_grid(edges: [i64; 3]) -> GizmoAsset {
    let mut grid = GizmoAsset::new();
    for axis in 0..3 {
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        let mut line = |i: i64, j: i64| {
            let mut start = Vec3::ZERO;
            start[u] = i as f32;
            start[v] = j as f32;
            let mut end = start;
            end[axis] = edges[axis] as f32;
            grid.line(start, end, Color::WHITE);
        };
        for i in 0..=edges[u] {
            line(i, 0);
            line(i, edges[v]);
        }
        for j in 1..edges[v] {
            line(0, j);
            line(edges[u], j);
        }
    }
    grid
}

fn drive_visit(
    mut commands: Commands,
    control: Res<LocalControl>,
    window: Single<&Window, With<PrimaryWindow>>,
    visit: Option<Single<(Entity, &SpaceVisit)>>,
    camera_actions: Query<&Actions<SpaceCamera>>,
    mut main_cameras: Query<&mut Camera, With<LocalView>>,
    digital: Query<(&Function, &Action<DigitalInput>)>,
    look: Query<&Action<LookInput>>,
    config: Res<ClientConfigStore>,
    mut tune: ResMut<ClientMarionetteInputSettings>,
    mut controller: ResMut<ClientPlayerController>,
    mut frames: MessageWriter<ClientFunctionFrame>,
    mut capturing: Local<bool>,
) {
    let Some(visit) = visit else { return };
    let (entity, visit) = *visit;
    if !control.item_space_open() {
        if let Ok(mut camera) = main_cameras.get_mut(visit.main_view) {
            camera.is_active = true;
        }
        commands.entity(entity).despawn();
        *controller = ClientPlayerController::default();
        *capturing = false;
        return;
    }
    controller.set_input_enabled(window.focused);
    tune.camera_move_speed = config.settings().camera.move_speed;
    tune.mouse_sensitivity = config.settings().controls.mouse_sensitivity;
    let mut frame = ClientFunctionFrame::default();
    if window.focused
        && let Some(camera) = controller.camera()
        && let Ok(actions) = camera_actions.get(camera)
    {
        for (function, action) in digital.iter_many(actions).matched() {
            if **action {
                frame.held.insert(function.name().to_owned());
            }
        }
        if *capturing {
            let motion = look
                .iter_many(actions)
                .matched()
                .map(|action| **action)
                .sum();
            frame
                .motion
                .insert(Function::Look.name().to_owned(), motion);
        }
    }
    *capturing = window.focused;
    frames.write(frame);
}

fn clear_camera_binding(mut controller: ResMut<ClientPlayerController>) {
    *controller = ClientPlayerController::default();
}
