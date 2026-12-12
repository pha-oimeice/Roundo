use bevy::{input::InputSystems, prelude::*, window::PrimaryWindow};
use bevy_enhanced_input::prelude::*;
use roundo_marionette::{
    ClientFunctionFrame, ClientMarionetteInputSettings, ClientPlayerController,
    MarionetteClientPlugin, MarionetteClientSet,
};

use super::{LocalControl, LocalScreen};
use crate::launcher::{
    config_store::ClientConfigStore,
    local_input::{DigitalInput, Function, LookInput},
};

pub(super) struct DetachedCameraPlugin;

impl Plugin for DetachedCameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MarionetteClientPlugin)
            .add_input_context::<DetachedCamera>()
            .add_systems(
                PreUpdate,
                sync_context
                    .after(InputSystems)
                    .before(EnhancedInputSystems::Update),
            )
            .add_systems(Update, drive_camera.before(MarionetteClientSet::Input));
    }
}

#[derive(Component)]
struct DetachedCamera;

pub(in crate::launcher) fn attach_detached_camera(commands: &mut Commands, camera: Entity) {
    commands
        .entity(camera)
        .insert((DetachedCamera, ContextActivity::<DetachedCamera>::INACTIVE));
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
            ActionOf::<DetachedCamera>::new(camera),
        ));
    }
    commands.spawn((
        Function::Look,
        Action::<LookInput>::new(),
        ActionOf::<DetachedCamera>::new(camera),
    ));
}

fn wants_input(screen: LocalScreen, control: LocalControl, window: &Window) -> bool {
    window.focused
        && matches!(
            (screen, control),
            (LocalScreen::Game, LocalControl::FactoryManager)
                | (LocalScreen::Editor, LocalControl::Playing)
        )
}

fn sync_context(
    mut commands: Commands,
    screen: Res<State<LocalScreen>>,
    control: Res<LocalControl>,
    window: Single<&Window, With<PrimaryWindow>>,
    controller: Res<ClientPlayerController>,
    cameras: Query<(Entity, &ContextActivity<DetachedCamera>)>,
) {
    for (camera, activity) in &cameras {
        let active =
            wants_input(*screen.get(), *control, &window) && controller.is_bound_to(camera);
        if **activity != active {
            commands
                .entity(camera)
                .insert(ContextActivity::<DetachedCamera>::new(active));
        }
    }
}

fn drive_camera(
    screen: Res<State<LocalScreen>>,
    control: Res<LocalControl>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera_actions: Query<(&Actions<DetachedCamera>, &ContextActivity<DetachedCamera>)>,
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
        (**context && wants_input(*screen.get(), *control, &window)).then_some((camera, actions))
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
