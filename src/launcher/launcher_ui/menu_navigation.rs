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
use bevy_enhanced_input::prelude::*;
use roundo_creature::GazeOrientation;

use super::super::{
    local_game::{FactoryManagerMode, LocalControl, LocalScreen, LocalView, sync_capture},
    local_input::{Function, ShortcutGate, spawn_binding, sync_configured_bindings},
};
use super::{
    back_from_launcher_panel,
    controls::{ControlsCapture, ControlsState},
    game_debug::DebugOverlay,
    inventory::{GridView, InventoryPointer, InventoryPointerRouting},
};

pub(super) struct MenuNavigationPlugin;

impl Plugin for MenuNavigationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MenuBack>()
            .add_input_context::<ShortcutContext>()
            .add_input_condition::<ShortcutGate>()
            .add_systems(Startup, spawn_shortcuts)
            .add_systems(
                First,
                reserve_secondary_click.in_set(PickingSystems::PostInput),
            )
            .add_systems(
                PreUpdate,
                (sync_shortcut_gates, reserve_shortcut_keys)
                    .chain()
                    .after(InputSystems)
                    .after(PickingSystems::Hover)
                    .after(InventoryPointerRouting)
                    .after(sync_configured_bindings)
                    .before(EnhancedInputSystems::Update)
                    .before(InputFocusSystems::Dispatch),
            )
            .add_systems(
                PreUpdate,
                route_shortcuts
                    .after(EnhancedInputSystems::Update)
                    .before(InputFocusSystems::Dispatch)
                    .before(sync_capture),
            )
            .add_systems(
                Update,
                back_from_launcher_panel
                    .after(ControlsCapture)
                    .run_if(in_state(LocalScreen::Launcher)),
            );
    }
}

/// One Back request per frame for the active menu. Its handler closes only the top layer.
#[derive(Resource, Default)]
pub(super) struct MenuBack(pub(super) bool);

#[derive(Component)]
struct ShortcutContext;

#[derive(InputAction)]
#[action_output(bool)]
struct ShortcutInput;

#[derive(Clone, Copy, Component)]
pub(super) enum Shortcut {
    PauseOrBack,
    SecondaryBack,
    GameMenu,
    Inventory,
    DebugOverlay,
    CycleView,
}

impl Shortcut {
    fn configurable_function(self) -> Option<Function> {
        match self {
            Self::GameMenu => Some(Function::GameMenu),
            Self::Inventory => Some(Function::Inventory),
            Self::DebugOverlay => Some(Function::DebugOverlay),
            Self::CycleView => Some(Function::CycleView),
            Self::PauseOrBack | Self::SecondaryBack => None,
        }
    }
}

fn spawn_shortcuts(mut commands: Commands) {
    let context = commands.spawn(ShortcutContext).id();
    // Escape and secondary Back are host controls, not editable slots.
    for (shortcut, reserved_binding) in [
        (Shortcut::PauseOrBack, Some(KeyCode::Escape.into())),
        (Shortcut::SecondaryBack, Some(MouseButton::Right.into())),
        (Shortcut::GameMenu, None),
        (Shortcut::Inventory, None),
        (Shortcut::DebugOverlay, None),
        (Shortcut::CycleView, None),
    ] {
        let mut action = commands.spawn((
            shortcut,
            Action::<ShortcutInput>::new(),
            ActionOf::<ShortcutContext>::new(context),
            ActionSettings {
                require_reset: reserved_binding.is_none(),
                ..Default::default()
            },
        ));
        if let Some(function) = shortcut.configurable_function() {
            action.insert(function);
        }
        let action = action.id();
        if let Some(binding) = reserved_binding {
            spawn_binding(&mut commands, action, binding, true);
        }
    }
}

fn sync_shortcut_gates(
    screen: Res<State<LocalScreen>>,
    control: Res<LocalControl>,
    factory: Option<Res<FactoryManagerMode>>,
    controls: Res<ControlsState>,
    window: Single<&Window, With<PrimaryWindow>>,
    hover: Res<HoverMap>,
    inventory_pointer: Res<InventoryPointer>,
    ui: Query<(), With<Node>>,
    shortcuts: Query<&Shortcut>,
    mut gates: Query<(&Binding, &BindingOf, &mut ShortcutGate)>,
) {
    let game_shortcuts = *screen.get() == LocalScreen::Game
        && *control != LocalControl::Loading
        && controls.capture.is_none();
    let editor_tools_shortcut = *screen.get() == LocalScreen::Editor
        && matches!(*control, LocalControl::Playing | LocalControl::GameMenu { .. });
    let primary_on_ui = *control != LocalControl::Playing
        && hover
            .0
            .get(&PointerId::Mouse)
            .is_some_and(|hits| hits.keys().any(|&target| ui.contains(target)));
    for (binding, action, mut gate) in &mut gates {
        let shortcut = shortcuts.get(action.0).expect("shortcut binding owner");
        let configured_shortcut_active = game_shortcuts
            || (editor_tools_shortcut && matches!(shortcut, Shortcut::GameMenu));
        let blocked = !window.focused
            || (shortcut.configurable_function().is_some() && !configured_shortcut_active)
            || (factory.is_some()
                && matches!(shortcut, Shortcut::DebugOverlay | Shortcut::CycleView))
            || (matches!(shortcut, Shortcut::CycleView) && *control != LocalControl::Playing)
            || (matches!(shortcut, Shortcut::Inventory)
                && matches!(
                    *control,
                    LocalControl::PauseMenu | LocalControl::FactoryMenu
                ))
            || (*binding == MouseButton::Left.into() && primary_on_ui)
            || (*binding == MouseButton::Right.into() && inventory_pointer.secondary_claimed);
        // Keep evaluating Press on blocked bindings so a held click cannot fire
        // later just because its pointer moved off the widget.
        if gate.blocked != blocked {
            gate.blocked = blocked;
        }
    }
}

fn reserve_shortcut_keys(
    window: Single<Entity, With<PrimaryWindow>>,
    shortcuts: Query<(&Binding, &ShortcutGate)>,
    mut keyboard: ResMut<Messages<KeyboardInput>>,
    mut cursor: Local<MessageCursor<KeyboardInput>>,
) {
    // Enhanced Input evaluates ButtonInput, not focused KeyboardInput messages.
    // Filter only the widget delivery; shortcut activation is evaluated by the library.
    let reserved = |event: &KeyboardInput| {
        event.window == *window
            && event.state.is_pressed()
            && shortcuts
                .iter()
                .any(|(binding, gate)| !gate.blocked && *binding == event.key_code.into())
    };
    if cursor.clone().read(&keyboard).any(reserved) {
        let remaining: Vec<_> = cursor
            .read(&keyboard)
            .filter(|event| !reserved(event))
            .cloned()
            .collect();
        keyboard.clear();
        keyboard.write_batch(remaining);
    }
    cursor.clear(&keyboard);
}

fn route_shortcuts(
    screen: Res<State<LocalScreen>>,
    mut control: ResMut<LocalControl>,
    factory: Option<Res<FactoryManagerMode>>,
    mut back: ResMut<MenuBack>,
    overlay: Option<Single<&mut DebugOverlay>>,
    view: Option<Single<(&ChildOf, &mut LocalView)>>,
    inventory_view: Option<Single<&mut GridView>>,
    gaze: Query<&GazeOrientation>,
    controls: Res<ControlsState>,
    window: Single<&Window, With<PrimaryWindow>>,
    shortcuts: Query<(&Shortcut, &TriggerState)>,
) {
    back.0 = false;
    if controls.capture.is_some() {
        return;
    }
    let mut escape = false;
    let mut secondary = false;
    let mut game_menu = false;
    let mut inventory = false;
    let mut debug_overlay = false;
    let mut cycle_view = false;
    for (shortcut, state) in &shortcuts {
        if *state != TriggerState::Fired {
            continue;
        }
        match shortcut {
            Shortcut::PauseOrBack => escape = true,
            Shortcut::SecondaryBack => secondary = true,
            Shortcut::GameMenu => game_menu = true,
            Shortcut::Inventory => inventory = true,
            Shortcut::DebugOverlay => debug_overlay = true,
            Shortcut::CycleView => cycle_view = true,
        }
    }
    match *screen.get() {
        LocalScreen::Launcher => {
            back.0 = escape || secondary;
            return;
        }
        LocalScreen::Editor => {
            if *control == LocalControl::PauseMenu {
                if escape {
                    *control = LocalControl::Playing;
                }
            } else if escape || !window.focused {
                *control = LocalControl::PauseMenu;
            } else if game_menu {
                *control = if control.game_menu_open() {
                    LocalControl::Playing
                } else {
                    LocalControl::GameMenu { inventory_open: false }
                };
            }
            return;
        }
        LocalScreen::Game => {}
    }
    if *control == LocalControl::Loading {
        return;
    }
    if factory.is_some() {
        if *control == LocalControl::PauseMenu {
            back.0 = escape || secondary || game_menu;
        } else if escape || !window.focused {
            *control = LocalControl::PauseMenu;
        } else {
            match *control {
                LocalControl::FactoryManager if game_menu => *control = LocalControl::FactoryMenu,
                LocalControl::FactoryManager if inventory => *control = LocalControl::Inventory,
                LocalControl::FactoryMenu => back.0 = game_menu || secondary,
                LocalControl::Inventory if game_menu => *control = LocalControl::FactoryMenu,
                LocalControl::Inventory if inventory => *control = LocalControl::FactoryManager,
                LocalControl::Inventory if secondary => {
                    if !inventory_view.is_some_and(|mut view| view.back()) {
                        *control = LocalControl::FactoryManager;
                    }
                }
                _ => {}
            }
        }
        return;
    }
    if debug_overlay {
        let mut overlay = overlay.expect("in-game debug overlay").into_inner();
        overlay.enabled = !overlay.enabled;
    }
    if (escape || secondary)
        && control.inventory_open()
        && inventory_view.is_some_and(|mut view| view.back())
    {
        return;
    }
    if *control == LocalControl::Playing {
        if escape || !window.focused {
            *control = LocalControl::PauseMenu;
        } else if game_menu {
            *control = LocalControl::GameMenu {
                inventory_open: inventory,
            };
        } else if inventory {
            *control = LocalControl::Inventory;
        } else if cycle_view {
            let (parent, mut view) = view.expect("playing local game has a camera").into_inner();
            view.cycle(
                gaze.get(parent.parent())
                    .expect("local character has gaze")
                    .0,
            );
        }
    } else if *control == LocalControl::Inventory {
        if escape || secondary || inventory {
            *control = LocalControl::Playing;
        } else if game_menu {
            *control = LocalControl::GameMenu {
                inventory_open: true,
            };
        }
    } else if let LocalControl::GameMenu { inventory_open } = *control {
        if (escape || secondary) && inventory_open {
            *control = LocalControl::GameMenu {
                inventory_open: false,
            };
        } else if escape || secondary || game_menu {
            back.0 = true;
        } else if inventory {
            *control = LocalControl::GameMenu {
                inventory_open: !inventory_open,
            };
        }
    } else {
        back.0 = escape || game_menu || secondary;
    }
}

fn reserve_secondary_click(
    control: Res<LocalControl>,
    mut pointer_inputs: ResMut<Messages<PointerInput>>,
    mut inventory: ResMut<InventoryPointer>,
    mut cursor: Local<MessageCursor<PointerInput>>,
) {
    inventory.inputs.clear();
    inventory.secondary_claimed = false;
    if control.inventory_open() {
        inventory.inputs.extend(
            cursor
                .clone()
                .read(&pointer_inputs)
                .filter(|input| input.pointer_id == PointerId::Mouse)
                .cloned(),
        );
    }
    let is_mouse_secondary = |input: &PointerInput| {
        input.pointer_id == PointerId::Mouse
            && matches!(
                input.action,
                PointerAction::Press(PointerButton::Secondary)
                    | PointerAction::Release(PointerButton::Secondary)
            )
    };
    if cursor.clone().read(&pointer_inputs).any(is_mouse_secondary) {
        // Inventory has its own copy of the ordered stream. Elsewhere secondary
        // remains Back, so do not deliver it to picking widgets.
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
