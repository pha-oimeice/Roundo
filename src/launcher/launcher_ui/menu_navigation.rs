use bevy::{
    ecs::message::MessageCursor,
    input::{InputSystems, keyboard::KeyboardInput},
    input_focus::InputFocusSystems,
    picking::{
        PickingSystems,
        hover::HoverMap,
        pointer::{PointerAction, PointerButton, PointerId, PointerInput},
    },
    prelude::*,
    window::PrimaryWindow,
};
use bevy_enhanced_input::prelude::Binding;

use super::super::{
    local_game::{LocalControl, LocalScreen, sync_capture},
    local_input::LocalBindings,
};
use super::{
    back_from_launcher_panel,
    controls::{ControlsCapture, ControlsState},
};

pub(super) struct MenuNavigationPlugin;

impl Plugin for MenuNavigationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MenuBack>()
            .add_systems(
                First,
                reserve_secondary_click.in_set(PickingSystems::PostInput),
            )
            .add_systems(
                PreUpdate,
                route_game_menu_input
                    .after(InputSystems)
                    .after(PickingSystems::Hover)
                    .before(InputFocusSystems::Dispatch)
                    .before(sync_capture)
                    .run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(
                Update,
                (route_launcher_back, back_from_launcher_panel)
                    .chain()
                    .after(ControlsCapture)
                    .run_if(in_state(LocalScreen::Launcher)),
            );
    }
}

/// One Back request per frame for the active menu. Its handler closes only the top layer.
#[derive(Resource, Default)]
pub(super) struct MenuBack(pub(super) bool);

fn route_launcher_back(
    mut back: ResMut<MenuBack>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
) {
    // Read after the focused dialog and binding capture have had a chance to consume input.
    back.0 = keys.just_pressed(KeyCode::Escape) || secondary_back(&mouse);
}

fn route_game_menu_input(
    mut control: ResMut<LocalControl>,
    mut back: ResMut<MenuBack>,
    controls: Res<ControlsState>,
    bindings: Res<LocalBindings>,
    window: Single<(Entity, &Window), With<PrimaryWindow>>,
    mouse: Res<ButtonInput<MouseButton>>,
    hover: Res<HoverMap>,
    ui: Query<(), With<Node>>,
    mut keyboard: ResMut<Messages<KeyboardInput>>,
    mut cursor: Local<MessageCursor<KeyboardInput>>,
) {
    back.0 = false;
    let (entity, window) = *window;
    if *control == LocalControl::Loading || controls.capture.is_some() {
        cursor.clear(&keyboard);
        return;
    }

    let is_shortcut = |event: &KeyboardInput| {
        event.window == entity
            && event.state.is_pressed()
            && (event.key_code == KeyCode::Escape
                || bindings.game_menu.contains(&event.key_code.into()))
    };
    let mut escape = false;
    let mut game_menu = false;
    if cursor.clone().read(&keyboard).any(is_shortcut) {
        // A menu shortcut takes precedence over widget input, including Bevy's Tab navigation.
        let remaining: Vec<_> = cursor
            .read(&keyboard)
            .filter(|event| {
                if !is_shortcut(event) {
                    return true;
                }
                if !event.repeat {
                    if event.key_code == KeyCode::Escape {
                        escape = true;
                    } else {
                        game_menu = true;
                    }
                }
                false
            })
            .cloned()
            .collect();
        keyboard.clear();
        keyboard.write_batch(remaining);
    }
    cursor.clear(&keyboard);

    game_menu |= bindings.game_menu.iter().any(|binding| {
        let Binding::MouseButton { button, .. } = *binding else {
            return false;
        };
        // Keep primary clicks on widgets usable when the same button is bound to the menu.
        mouse.just_pressed(button)
            && (button != MouseButton::Left
                || *control == LocalControl::Playing
                || !hover
                    .0
                    .get(&PointerId::Mouse)
                    .is_some_and(|hits| hits.keys().any(|&target| ui.contains(target))))
    });

    if *control == LocalControl::Playing {
        if escape || !window.focused {
            *control = LocalControl::PauseMenu;
        } else if game_menu {
            *control = LocalControl::GameMenu;
        }
    } else if window.focused {
        back.0 = escape || game_menu || secondary_back(&mouse);
    }
}

fn secondary_back(mouse: &ButtonInput<MouseButton>) -> bool {
    mouse.just_pressed(MouseButton::Right)
}

fn reserve_secondary_click(
    mut pointer_inputs: ResMut<Messages<PointerInput>>,
    mut cursor: Local<MessageCursor<PointerInput>>,
) {
    let is_mouse_secondary = |input: &PointerInput| {
        input.pointer_id == PointerId::Mouse
            && matches!(
                input.action,
                PointerAction::Press(PointerButton::Secondary)
                    | PointerAction::Release(PointerButton::Secondary)
            )
    };
    if cursor.clone().read(&pointer_inputs).any(is_mouse_secondary) {
        // Leave raw mouse input for Back and rebinding. Requeue only new picking input.
        let inputs: Vec<_> = cursor
            .read(&pointer_inputs)
            .filter(|input| !is_mouse_secondary(input))
            .cloned()
            .collect();
        pointer_inputs.clear();
        pointer_inputs.write_batch(inputs);
    }
    cursor.clear(&pointer_inputs);
}
