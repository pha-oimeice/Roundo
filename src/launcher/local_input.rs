use std::{collections::BTreeSet, time::Duration};

use bevy::{picking::pointer::PointerButton, prelude::*};
use bevy_enhanced_input::prelude::*;
use roundo_contracts::GAME_DOUBLE_CLICK_INTERVAL;
use roundo_creature::JumpInput;
use roundo_infrastructure::user_config::{ClientInputKey, ClientSettingsConfig};
use roundo_marionette::{
    LOOK_FUNCTION, MOVE_BACKWARD_FUNCTION, MOVE_DOWN_FUNCTION, MOVE_FORWARD_FUNCTION,
    MOVE_LEFT_FUNCTION, MOVE_RIGHT_FUNCTION, MOVE_UP_FUNCTION,
};

use super::{config_store::ClientConfigStore, local_game::LocalControl};

#[derive(Component, Clone, Copy)]
pub(super) enum Function {
    Left,
    Right,
    Forward,
    Backward,
    Jump,
    Dash,
    Crouch,
    Look,
    DetachedUp,
    DetachedDown,
    GameMenu,
    Inventory,
    AttributeGraphPan,
    AttributeGraphSelect,
    InventoryPan,
    InventoryMoveItem,
    InventoryInspect,
    InventoryContext,
    DebugOverlay,
    CycleView,
}

impl Function {
    const ALL: [Self; 20] = [
        Self::Left,
        Self::Right,
        Self::Forward,
        Self::Backward,
        Self::Jump,
        Self::Dash,
        Self::Crouch,
        Self::Look,
        Self::DetachedUp,
        Self::DetachedDown,
        Self::GameMenu,
        Self::Inventory,
        Self::AttributeGraphPan,
        Self::AttributeGraphSelect,
        Self::InventoryPan,
        Self::InventoryMoveItem,
        Self::InventoryInspect,
        Self::InventoryContext,
        Self::DebugOverlay,
        Self::CycleView,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Left => MOVE_LEFT_FUNCTION,
            Self::Right => MOVE_RIGHT_FUNCTION,
            Self::Forward => MOVE_FORWARD_FUNCTION,
            Self::Backward => MOVE_BACKWARD_FUNCTION,
            Self::Jump => "roundo.jump",
            Self::Dash => "roundo.dash",
            Self::Crouch => "roundo.crouch",
            Self::Look => LOOK_FUNCTION,
            Self::DetachedUp => MOVE_UP_FUNCTION,
            Self::DetachedDown => MOVE_DOWN_FUNCTION,
            Self::GameMenu => "roundo.game-menu",
            Self::Inventory => "roundo.inventory",
            Self::AttributeGraphPan => "roundo.attribute-graph-pan",
            Self::AttributeGraphSelect => "roundo.attribute-graph-select",
            Self::InventoryPan => "roundo.inventory-pan",
            Self::InventoryMoveItem => "roundo.inventory-move-item",
            Self::InventoryInspect => "roundo.inventory-inspect",
            Self::InventoryContext => "roundo.inventory-context",
            Self::DebugOverlay => "roundo.debug-overlay",
            Self::CycleView => "roundo.cycle-view",
        }
    }

    pub(super) fn matches_pointer_button(
        self,
        settings: &ClientSettingsConfig,
        button: PointerButton,
    ) -> bool {
        self.bound_keys(settings)
            .any(|key| pointer_button(key) == Some(button))
    }

    pub(super) fn bound_keys(
        self,
        settings: &ClientSettingsConfig,
    ) -> impl Iterator<Item = ClientInputKey> + '_ {
        settings.input_bindings.iter().filter_map(move |edge| {
            settings.input_slots[&edge.slot]
                .functions
                .contains(self.name())
                .then_some(edge.key)
        })
    }
}

fn pointer_button(key: ClientInputKey) -> Option<PointerButton> {
    match key {
        ClientInputKey::MouseLeft => Some(PointerButton::Primary),
        ClientInputKey::MouseRight => Some(PointerButton::Secondary),
        ClientInputKey::MouseMiddle => Some(PointerButton::Middle),
        _ => None,
    }
}

pub(super) fn validate_input_functions(settings: &ClientSettingsConfig) -> Result<(), String> {
    for slot in settings.input_slots.values() {
        for name in &slot.functions {
            if !Function::ALL.iter().any(|function| function.name() == name) {
                return Err(format!("Unknown local input function `{name}`"));
            }
        }
    }
    for edge in &settings.input_bindings {
        let slot = settings
            .input_slots
            .get(&edge.slot)
            .ok_or_else(|| format!("Input binding references unknown slot `{}`", edge.slot))?;
        for name in &slot.functions {
            let valid = if name == Function::AttributeGraphPan.name()
                || name == Function::AttributeGraphSelect.name()
            {
                // Secondary press/release are reserved by launcher menu navigation.
                pointer_button(edge.key).is_some_and(|button| button != PointerButton::Secondary)
            } else if [
                Function::InventoryPan,
                Function::InventoryMoveItem,
                Function::InventoryInspect,
                Function::InventoryContext,
            ]
            .into_iter()
            .any(|function| function.name() == name)
            {
                pointer_button(edge.key).is_some()
            } else {
                (name == LOOK_FUNCTION) == (edge.key == ClientInputKey::MouseMotion)
            };
            if !valid {
                return Err(format!(
                    "Input `{}` in slot `{}` is not valid for function `{name}`",
                    physical_binding(edge.key),
                    edge.slot,
                ));
            }
        }
    }
    for key in Function::InventoryContext.bound_keys(settings) {
        for function in [
            Function::InventoryPan,
            Function::InventoryMoveItem,
            Function::InventoryInspect,
        ] {
            if function.bound_keys(settings).any(|other| other == key) {
                return Err(format!(
                    "Input `{}` cannot bind both Inventory Context and `{}`",
                    physical_binding(key),
                    function.name(),
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn spawn_character_actions(commands: &mut Commands, character: Entity) {
    for function in Function::ALL {
        let context = ActionOf::<LocalCharacter>::new(character);
        match function {
            Function::Look => {
                commands.spawn((function, Action::<LookInput>::new(), context));
            }
            Function::Crouch => {
                commands.spawn((function, Action::<CrouchInput>::new(), context));
            }
            Function::Dash | Function::Jump => {
                commands.spawn((
                    function,
                    Action::<DigitalInput>::new(),
                    ActionSettings {
                        require_reset: true,
                        ..Default::default()
                    },
                    context,
                ));
            }
            Function::Left | Function::Right | Function::Forward | Function::Backward => {
                commands.spawn((function, Action::<DigitalInput>::new(), context));
            }
            Function::DetachedUp
            | Function::DetachedDown
            | Function::GameMenu
            | Function::Inventory
            | Function::AttributeGraphPan
            | Function::AttributeGraphSelect
            | Function::InventoryPan
            | Function::InventoryMoveItem
            | Function::InventoryInspect
            | Function::InventoryContext
            | Function::DebugOverlay
            | Function::CycleView => {}
        }
    }
}

/// Reconcile editable slots directly with Enhanced Input's binding entities.
pub(super) fn sync_configured_bindings(
    config: Res<ClientConfigStore>,
    actions: Query<(Entity, Ref<Function>, Option<&Bindings>)>,
    bindings: Query<&Binding>,
    mut commands: Commands,
) {
    let settings = config.settings();
    for (action, function, current) in &actions {
        if !config.is_changed() && !function.is_added() {
            continue;
        }
        // Multiple slots can reach the same action and key. Materialize that edge only once.
        let keys: BTreeSet<_> = function.bound_keys(settings).collect();
        let mut desired: Vec<_> = keys.into_iter().map(physical_binding).collect();
        for entity in current.into_iter().flatten() {
            let binding = bindings.get(entity).expect("binding entity has an input");
            if let Some(index) = desired.iter().position(|candidate| candidate == binding) {
                desired.swap_remove(index);
            } else {
                commands.entity(entity).despawn();
            }
        }
        let press_only = matches!(
            *function,
            Function::GameMenu | Function::Inventory | Function::DebugOverlay | Function::CycleView
        );
        for binding in desired {
            if matches!(*function, Function::Dash) {
                commands.spawn((binding, BindingOf(action), Press::default()));
            } else {
                spawn_binding(&mut commands, action, binding, press_only);
            }
        }
    }
}

pub(super) fn spawn_binding(
    commands: &mut Commands,
    action: Entity,
    binding: Binding,
    press_only: bool,
) {
    let mut entity = commands.spawn((binding, BindingOf(action)));
    if press_only {
        // Alternative keys must have independent press edges.
        entity.insert((Press::default(), ShortcutGate::default()));
    }
}

#[derive(Component, Debug, Default)]
pub(super) struct ShortcutGate {
    pub(super) blocked: bool,
}

impl InputCondition for ShortcutGate {
    fn evaluate(&mut self, _: &ActionsQuery, _: &ContextTime, _: ActionValue) -> TriggerState {
        if self.blocked {
            TriggerState::None
        } else {
            TriggerState::Fired
        }
    }

    fn kind(&self) -> ConditionKind {
        ConditionKind::Blocker
    }
}

#[derive(Component)]
pub(super) struct LocalCharacter;

#[derive(InputAction)]
#[action_output(bool)]
pub(super) struct DigitalInput;

#[derive(InputAction)]
#[action_output(bool)]
pub(super) struct CrouchInput;

#[derive(InputAction)]
#[action_output(Vec2)]
pub(super) struct LookInput;

/// Tracks one logical input and consumes each completed pair.
#[derive(Default)]
pub(super) struct DoubleClick {
    first_press: Option<Duration>,
}

impl DoubleClick {
    pub(super) fn press(&mut self, now: Duration) -> bool {
        if let Some(first) = self.first_press.take()
            && now
                .checked_sub(first)
                .expect("presses use a monotonic clock")
                <= GAME_DOUBLE_CLICK_INTERVAL
        {
            return true;
        }
        self.first_press = Some(now);
        false
    }
}

#[derive(Component, Default)]
pub(super) struct LocalIntent {
    pub(super) movement: Vec3,
    pub(super) pending_look: Vec2,
    pub(super) dash_pending: bool,
    pub(super) crouch_held: bool,
    pub(super) jump: JumpInput,
    jump_double_click: DoubleClick,
    capturing: bool,
}

pub(super) fn sample_actions(
    control: Res<LocalControl>,
    time: Res<Time<Real>>,
    character: Option<
        Single<(Option<&Actions<LocalCharacter>>, &mut LocalIntent), With<LocalCharacter>>,
    >,
    digital: Query<(&Function, &Action<DigitalInput>)>,
    crouch: Query<&Action<CrouchInput>>,
    look: Query<&Action<LookInput>>,
) {
    let Some(character) = character else { return };
    let (actions, mut intent) = character.into_inner();
    // A shortcut can enter a menu after evaluation but before gameplay samples the actions.
    if *control != LocalControl::Playing {
        *intent = LocalIntent::default();
        return;
    }
    let mut movement = Vec3::ZERO;
    let mut jump = false;
    intent.crouch_held = false;
    if let Some(actions) = actions {
        intent.crouch_held = crouch.iter_many(actions).matched().any(|action| **action);
        for (function, action) in digital.iter_many(actions).matched() {
            let strength = f32::from(**action);
            match function {
                Function::Left => movement.x -= strength,
                Function::Right => movement.x += strength,
                Function::Forward => movement.z += strength,
                Function::Backward => movement.z -= strength,
                Function::Jump => jump = **action,
                Function::Dash => intent.dash_pending |= **action,
                Function::Crouch
                | Function::Look
                | Function::DetachedUp
                | Function::DetachedDown
                | Function::GameMenu
                | Function::Inventory
                | Function::AttributeGraphPan
                | Function::AttributeGraphSelect
                | Function::InventoryPan
                | Function::InventoryMoveItem
                | Function::InventoryInspect
                | Function::InventoryContext
                | Function::DebugOverlay
                | Function::CycleView => unreachable!("not a character digital action"),
            }
        }
        // Ignore mouse movement sampled while transitioning from menu to capture.
        if intent.capturing {
            for action in look.iter_many(actions).matched() {
                intent.pending_look += **action;
            }
        }
    }
    intent.movement = movement;
    if jump && !intent.jump.held {
        let double_pressed = intent.jump_double_click.press(time.elapsed());
        intent.jump.pressed = true;
        intent.jump.double_pressed |= double_pressed;
    }
    intent.jump.held = jump;
    intent.capturing = true;
}

pub(super) fn physical_binding(key: ClientInputKey) -> Binding {
    use ClientInputKey::*;
    match key {
        Digit0 => KeyCode::Digit0,
        Digit1 => KeyCode::Digit1,
        Digit2 => KeyCode::Digit2,
        Digit3 => KeyCode::Digit3,
        Digit4 => KeyCode::Digit4,
        Digit5 => KeyCode::Digit5,
        Digit6 => KeyCode::Digit6,
        Digit7 => KeyCode::Digit7,
        Digit8 => KeyCode::Digit8,
        Digit9 => KeyCode::Digit9,
        Backspace => KeyCode::Backspace,
        Backquote => KeyCode::Backquote,
        Tab => KeyCode::Tab,
        KeyQ => KeyCode::KeyQ,
        KeyW => KeyCode::KeyW,
        KeyE => KeyCode::KeyE,
        KeyR => KeyCode::KeyR,
        KeyT => KeyCode::KeyT,
        KeyY => KeyCode::KeyY,
        KeyU => KeyCode::KeyU,
        KeyI => KeyCode::KeyI,
        KeyO => KeyCode::KeyO,
        KeyP => KeyCode::KeyP,
        CapsLock => KeyCode::CapsLock,
        KeyA => KeyCode::KeyA,
        KeyS => KeyCode::KeyS,
        KeyD => KeyCode::KeyD,
        KeyF => KeyCode::KeyF,
        KeyG => KeyCode::KeyG,
        KeyH => KeyCode::KeyH,
        KeyJ => KeyCode::KeyJ,
        KeyK => KeyCode::KeyK,
        KeyL => KeyCode::KeyL,
        Enter => KeyCode::Enter,
        ShiftLeft => KeyCode::ShiftLeft,
        KeyZ => KeyCode::KeyZ,
        KeyX => KeyCode::KeyX,
        KeyC => KeyCode::KeyC,
        KeyV => KeyCode::KeyV,
        KeyB => KeyCode::KeyB,
        KeyN => KeyCode::KeyN,
        KeyM => KeyCode::KeyM,
        ShiftRight => KeyCode::ShiftRight,
        ControlLeft => KeyCode::ControlLeft,
        AltLeft => KeyCode::AltLeft,
        Space => KeyCode::Space,
        AltRight => KeyCode::AltRight,
        ControlRight => KeyCode::ControlRight,
        ArrowLeft => KeyCode::ArrowLeft,
        ArrowUp => KeyCode::ArrowUp,
        ArrowDown => KeyCode::ArrowDown,
        ArrowRight => KeyCode::ArrowRight,
        F1 => KeyCode::F1,
        F2 => KeyCode::F2,
        F3 => KeyCode::F3,
        F4 => KeyCode::F4,
        F5 => KeyCode::F5,
        F6 => KeyCode::F6,
        F7 => KeyCode::F7,
        F8 => KeyCode::F8,
        F9 => KeyCode::F9,
        F10 => KeyCode::F10,
        F11 => KeyCode::F11,
        F12 => KeyCode::F12,
        PrintScreen => KeyCode::PrintScreen,
        ScrollLock => KeyCode::ScrollLock,
        Pause => KeyCode::Pause,
        Minus => KeyCode::Minus,
        Equal => KeyCode::Equal,
        BracketLeft => KeyCode::BracketLeft,
        BracketRight => KeyCode::BracketRight,
        Backslash => KeyCode::Backslash,
        Semicolon => KeyCode::Semicolon,
        Quote => KeyCode::Quote,
        Comma => KeyCode::Comma,
        Period => KeyCode::Period,
        Slash => KeyCode::Slash,
        SuperLeft => KeyCode::SuperLeft,
        SuperRight => KeyCode::SuperRight,
        ContextMenu => KeyCode::ContextMenu,
        Insert => KeyCode::Insert,
        Home => KeyCode::Home,
        PageUp => KeyCode::PageUp,
        Delete => KeyCode::Delete,
        End => KeyCode::End,
        PageDown => KeyCode::PageDown,
        NumLock => KeyCode::NumLock,
        NumpadDivide => KeyCode::NumpadDivide,
        NumpadMultiply => KeyCode::NumpadMultiply,
        NumpadSubtract => KeyCode::NumpadSubtract,
        NumpadAdd => KeyCode::NumpadAdd,
        NumpadEnter => KeyCode::NumpadEnter,
        NumpadDecimal => KeyCode::NumpadDecimal,
        Numpad0 => KeyCode::Numpad0,
        Numpad1 => KeyCode::Numpad1,
        Numpad2 => KeyCode::Numpad2,
        Numpad3 => KeyCode::Numpad3,
        Numpad4 => KeyCode::Numpad4,
        Numpad5 => KeyCode::Numpad5,
        Numpad6 => KeyCode::Numpad6,
        Numpad7 => KeyCode::Numpad7,
        Numpad8 => KeyCode::Numpad8,
        Numpad9 => KeyCode::Numpad9,
        MouseLeft => return MouseButton::Left.into(),
        MouseRight => return MouseButton::Right.into(),
        MouseMiddle => return MouseButton::Middle.into(),
        MouseBack => return MouseButton::Back.into(),
        MouseForward => return MouseButton::Forward.into(),
        MouseMotion => return Binding::mouse_motion(),
    }
    .into()
}
