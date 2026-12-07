use bevy::{
    camera::{ClearColorConfig, visibility::RenderLayers},
    ecs::system::SystemState,
    gizmos::{GizmoAsset, retained::Gizmo},
    input::InputSystems,
    prelude::*,
    ui::IsDefaultUiCamera,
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
                PreUpdate,
                sync_space_context
                    .after(InputSystems)
                    .before(EnhancedInputSystems::Update)
                    .run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(
                Update,
                drive_visit
                    .before(MarionetteClientSet::Input)
                    .run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(OnExit(LocalScreen::Game), clear_factory_manager);
    }
}

#[derive(Resource)]
pub(in crate::launcher) struct FactoryManagerMode {
    reality: Entity,
    visits: Vec<SpaceVisit>,
}

struct SpaceVisit {
    item: ItemId,
    instance: ItemInstanceId,
    grid: Entity,
    camera: Entity,
}

#[derive(Clone, Copy)]
pub(in crate::launcher) struct SpaceExit {
    from: Entity,
    keep: usize,
}

impl FactoryManagerMode {
    /// The current visit is not an exit. The nearest ancestor comes first.
    pub(in crate::launcher) fn exit_destinations(
        &self,
    ) -> impl Iterator<Item = (SpaceExit, Option<(usize, ItemId)>)> + '_ {
        let from = self.visits.last().expect("factory mode has a visit").camera;
        self.visits
            .iter()
            .enumerate()
            .take(self.visits.len() - 1)
            .rev()
            .map(move |(index, visit)| {
                let keep = index + 1;
                (SpaceExit { from, keep }, Some((keep, visit.item)))
            })
            .chain(std::iter::once((SpaceExit { from, keep: 0 }, None)))
    }
}

#[derive(Component)]
struct SpaceCamera;

pub(in crate::launcher) fn enter_item_space(
    world: &mut World,
    item: ItemId,
    instance: &ItemInstanceId,
) -> Result<(), String> {
    if !world.resource::<LocalControl>().inventory_open() {
        return Err("The item menu is no longer open".into());
    }
    let edges = checked_edges(world, item, instance)?;
    let (previous, previous_grid) = match world.get_resource::<FactoryManagerMode>() {
        Some(mode) => {
            let visit = mode.visits.last().expect("factory mode has a visit");
            (visit.camera, Some(visit.grid))
        }
        None => (
            world
                .query_filtered::<Entity, With<LocalView>>()
                .single(world)
                .map_err(|err| err.to_string())?,
            None,
        ),
    };
    if !world
        .get::<Camera>(previous)
        .is_some_and(|camera| camera.is_active)
        || previous_grid.is_some_and(|grid| !world.entities().contains(grid))
    {
        return Err("The current view is no longer active".into());
    }

    let layer = RenderLayers::layer(ITEM_SPACE_LAYER);
    let handle = world
        .resource_mut::<Assets<GizmoAsset>>()
        .add(boundary_grid(edges));
    let grid = world
        .spawn((
            DespawnOnExit(LocalScreen::Game),
            layer.clone(),
            Gizmo {
                handle,
                ..Default::default()
            },
        ))
        .id();
    let center = Vec3::from_array(edges.map(|length| length as f32 * 0.5));
    let camera = world
        .spawn((
            Name::new("Item Space Camera"),
            SpaceCamera,
            ContextActivity::<SpaceCamera>::INACTIVE,
            ChildOf(grid),
            IsDefaultUiCamera,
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
    set_view_active(world, previous, false);
    if let Some(grid) = previous_grid {
        // Retained gizmos filter by render layer, not inherited visibility.
        world.entity_mut(grid).insert(RenderLayers::none());
    }
    let visit = SpaceVisit {
        item,
        instance: instance.clone(),
        grid,
        camera,
    };
    if let Some(mut mode) = world.get_resource_mut::<FactoryManagerMode>() {
        mode.visits.push(visit);
    } else {
        world.insert_resource(FactoryManagerMode {
            reality: previous,
            visits: vec![visit],
        });
    }
    world
        .resource_mut::<ClientPlayerController>()
        .bind_camera(camera);
    *world.resource_mut::<LocalControl>() = LocalControl::FactoryManager;
    Ok(())
}

pub(in crate::launcher) fn exit_item_space(
    world: &mut World,
    exit: SpaceExit,
) -> Result<(), String> {
    if *world.resource::<LocalControl>() != LocalControl::FactoryMenu {
        return Err("The Exit Space menu is no longer open".into());
    }
    let mode = world.resource::<FactoryManagerMode>();
    if mode.visits.last().map(|visit| visit.camera) != Some(exit.from)
        || exit.keep >= mode.visits.len()
    {
        return Err("The space destination is no longer on the current path".into());
    }
    let (camera, parent) = if exit.keep == 0 {
        (mode.reality, None)
    } else {
        let visit = &mode.visits[exit.keep - 1];
        (
            visit.camera,
            Some((visit.grid, visit.item, visit.instance.clone())),
        )
    };
    if !world
        .get::<Camera>(camera)
        .is_some_and(|camera| !camera.is_active)
    {
        return Err("The destination camera is unavailable".into());
    }
    if let Some((grid, item, instance)) = &parent {
        if !world.entities().contains(*grid) {
            return Err("The destination view no longer exists".into());
        }
        checked_edges(world, *item, instance)?;
    }

    let mut mode = world
        .remove_resource::<FactoryManagerMode>()
        .expect("validated factory visit path");
    for visit in mode.visits.drain(exit.keep..).rev() {
        world.despawn(visit.grid);
    }
    set_view_active(world, camera, true);
    if let Some((grid, _, _)) = parent {
        world
            .entity_mut(grid)
            .insert(RenderLayers::layer(ITEM_SPACE_LAYER));
        world.insert_resource(mode);
        world
            .resource_mut::<ClientPlayerController>()
            .bind_camera(camera);
        *world.resource_mut::<LocalControl>() = LocalControl::FactoryManager;
    } else {
        *world.resource_mut::<ClientPlayerController>() = ClientPlayerController::default();
        *world.resource_mut::<LocalControl>() = LocalControl::Playing;
    }
    Ok(())
}

fn set_view_active(world: &mut World, entity: Entity, active: bool) {
    let mut view = world.entity_mut(entity);
    view.get_mut::<Camera>()
        .expect("validated view camera")
        .is_active = active;
    if active {
        view.insert(IsDefaultUiCamera);
    } else {
        view.remove::<IsDefaultUiCamera>();
    }
}

fn checked_edges(
    world: &mut World,
    item: ItemId,
    instance: &ItemInstanceId,
) -> Result<[i64; 3], String> {
    let space = SystemState::<LocalInventory>::new(world)
        .get_mut(world)
        .map_err(|err| err.to_string())?
        .item_space(item, instance)?;
    let [x, y, z, ..] = *space.axis_lengths(world).map_err(|err| err.to_string())? else {
        return Err("The free-camera view requires at least three axes".into());
    };
    // The debugger shows the XYZ section, with all unshown coordinates at the origin.
    Ok([x, y, z])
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

fn sync_space_context(
    mut commands: Commands,
    control: Res<LocalControl>,
    window: Single<&Window, With<PrimaryWindow>>,
    controller: Res<ClientPlayerController>,
    cameras: Query<(Entity, &ContextActivity<SpaceCamera>)>,
) {
    for (camera, activity) in &cameras {
        let active = *control == LocalControl::FactoryManager
            && window.focused
            && controller.is_bound_to(camera);
        if **activity != active {
            commands
                .entity(camera)
                .insert(ContextActivity::<SpaceCamera>::new(active));
        }
    }
}

fn drive_visit(
    control: Res<LocalControl>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera_actions: Query<(&Actions<SpaceCamera>, &ContextActivity<SpaceCamera>)>,
    digital: Query<(&Function, &Action<DigitalInput>)>,
    look: Query<&Action<LookInput>>,
    config: Res<ClientConfigStore>,
    mut tune: ResMut<ClientMarionetteInputSettings>,
    mut controller: ResMut<ClientPlayerController>,
    mut frames: MessageWriter<ClientFunctionFrame>,
    mut capturing: Local<Option<Entity>>,
) {
    let active = controller.camera().and_then(|camera| {
        let (actions, context) = camera_actions.get(camera).ok()?;
        (**context && *control == LocalControl::FactoryManager && window.focused)
            .then_some((camera, actions))
    });
    controller.set_input_enabled(active.is_some());
    let Some((camera, actions)) = active else {
        *capturing = None;
        return;
    };
    tune.camera_move_speed = config.settings().camera.move_speed;
    tune.mouse_sensitivity = config.settings().controls.mouse_sensitivity;
    let mut frame = ClientFunctionFrame::default();
    for (function, action) in digital.iter_many(actions).matched() {
        if **action {
            frame.held.insert(function.name().to_owned());
        }
    }
    if *capturing == Some(camera) {
        let motion = look
            .iter_many(actions)
            .matched()
            .map(|action| **action)
            .sum();
        frame
            .motion
            .insert(Function::Look.name().to_owned(), motion);
    }
    *capturing = Some(camera);
    frames.write(frame);
}

fn clear_factory_manager(mut commands: Commands, mut controller: ResMut<ClientPlayerController>) {
    commands.remove_resource::<FactoryManagerMode>();
    *controller = ClientPlayerController::default();
}
