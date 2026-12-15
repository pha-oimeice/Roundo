use bevy::{
    feathers::{
        controls::{FeathersTextInput, FeathersTextInputContainer},
        font_styles::InheritableFont,
    },
    input_focus::{FocusCause, InputFocus, tab_navigation::TabGroup},
    prelude::*,
    scene::Scene,
    text::EditableText,
    ui::InteractionDisabled,
    ui_widgets::{Activate, ScrollArea},
};
use roundo_local_coordinate::{AtomicVoxelRegistry, LocalCoordinate};

use super::{
    BACKGROUND, LauncherFont, LauncherRoot, LocalControl, LocalScreen, MenuEmojiFont,
    cursor_motion::CursorMotion,
    highlight::{Highlight, set_button_enabled},
    launcher_label_with_font, list_button, list_label, menu_emoji_scene, menu_icons,
    menu_rail::{self, RailSide},
    show_node,
};
use crate::launcher::structure_scene::StructureSession;

const SLICE_WIDTH: i64 = 16;

pub(super) struct StructureEditorPlugin;

impl Plugin for StructureEditorPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(LocalScreen::Editor), spawn_editor_ui)
            .add_systems(OnExit(LocalScreen::Editor), restore_launcher)
            .add_systems(
                Update,
                (sync_mode, sync_tools).run_if(in_state(LocalScreen::Editor)),
            );
    }
}

#[derive(Clone, Component, Default)]
struct EditorTools;

#[derive(Clone, Component, Default)]
struct EditorPause;

#[derive(Clone, Component, Default)]
struct QuitButton;

#[derive(Clone, Component, Default)]
struct JumpInput;

#[derive(Clone, Copy, Component)]
enum Action {
    Save,
    DiscardAndQuit,
    CycleVoxel,
    ToggleDependency,
    Step { axis: usize, direction: i64 },
    Jump,
}

#[derive(Clone, Copy, Component)]
enum Label {
    Document,
    Brush,
    Dependency,
    CellId(Cell),
    Slice,
    Notice,
}

#[derive(Clone, Copy, Component)]
struct Cell(i64, i64);

fn cell_position(session: &StructureSession, cell: Cell) -> Option<[i64; 3]> {
    let [x, y, z] = session.origin;
    let position = [x.checked_add(cell.0)?, y, z.checked_add(cell.1)?];
    session.draft.bounds.validate(&position).ok()?;
    Some(position)
}

fn step(session: &StructureSession, axis: usize, direction: i64) -> Option<i64> {
    let limit = session.draft.bounds.as_ref()[axis] - 1;
    let step = if axis == 1 { 1 } else { SLICE_WIDTH };
    let next = session.origin[axis]
        .saturating_add(direction * step)
        .clamp(0, limit / step * step);
    (next != session.origin[axis]).then_some(next)
}

fn jump(session: &mut StructureSession, input: &EditableText) -> Result<(), String> {
    let coordinate = input.value().to_string();
    let mut parts = coordinate.split_whitespace();
    let mut position = [0_i64; 3];
    for axis in &mut position {
        *axis = parts
            .next()
            .and_then(|value| value.parse().ok())
            .ok_or("Enter three integer coordinates: X Y Z.")?;
    }
    if parts.next().is_some() {
        return Err("Enter three integer coordinates: X Y Z.".into());
    }
    session
        .draft
        .bounds
        .validate(&position)
        .map_err(|error| error.to_string())?;
    let [x, y, z] = position;
    session.origin = [
        x / SLICE_WIDTH * SLICE_WIDTH,
        y,
        z / SLICE_WIDTH * SLICE_WIDTH,
    ];
    Ok(())
}

fn spawn_editor_ui(
    mut commands: Commands,
    font: Res<LauncherFont>,
    emoji: Res<MenuEmojiFont>,
    launcher: Single<(&mut Node, &mut Visibility), With<LauncherRoot>>,
    mut focus: ResMut<InputFocus>,
) {
    let (mut node, mut visibility) = launcher.into_inner();
    show_node(&mut node, &mut visibility, false);
    focus.clear();
    let font = font.0.clone();
    let hud_font = font.clone();
    let side = RailSide::Right;
    let icon = menu_emoji_scene(emoji.0.clone(), menu_icons::QUIT, 27.0);
    commands
        .spawn_scene(bsn! {
            @menu_rail::overlay_scene(side)
            EditorPause
            Children [
                @menu_rail::rail_scene(side)
                Children [
                    Node { flex_grow: 1.0 }
                    Pickable::IGNORE
                    --
                    @menu_rail::button_scene(side, font.clone(), "Quit", icon)
                    QuitButton
                    on(quit)
                ]
            ]
        })
        .insert(DespawnOnExit(LocalScreen::Editor));
    commands
        .spawn_scene(tools_scene(font))
        .insert(DespawnOnExit(LocalScreen::Editor));
    commands.spawn_scene(bsn! {
        Node {
            position_type: PositionType::Absolute, right: px(12), top: px(12), max_width: percent(40),
            padding: {UiRect::all(px(8))}, flex_direction: FlexDirection::Column,
        }
        BackgroundColor(BACKGROUND)
        Pickable::IGNORE
        Children [
            @label(hud_font.clone(), Label::Document)
            --
            @launcher_label_with_font(hud_font.clone(), "Game Menu: voxel tools · Esc: pause", 14.0)
            Pickable::IGNORE
            --
            @label(hud_font, Label::Notice)
        ]
    }).insert(DespawnOnExit(LocalScreen::Editor));
}

fn restore_launcher(
    launcher: Single<(&mut Node, &mut Visibility), With<LauncherRoot>>,
    mut focus: ResMut<InputFocus>,
) {
    let (mut node, mut visibility) = launcher.into_inner();
    show_node(&mut node, &mut visibility, true);
    focus.clear();
}

fn sync_mode(
    control: Res<LocalControl>,
    tools: Single<(&mut Node, &mut Visibility), (With<EditorTools>, Without<EditorPause>)>,
    pause: Single<(&mut Node, &mut Visibility), With<EditorPause>>,
    quit: Single<Entity, With<QuitButton>>,
    mut focus: ResMut<InputFocus>,
    mut cursor: ResMut<CursorMotion>,
) {
    let (mut tools_node, mut tools_visibility) = tools.into_inner();
    let (mut pause_node, mut pause_visibility) = pause.into_inner();
    let show_tools = control.game_menu_open();
    let show_pause = *control == LocalControl::PauseMenu;
    if (tools_node.display != Display::None) == show_tools
        && (pause_node.display != Display::None) == show_pause
    {
        return;
    }
    show_node(&mut tools_node, &mut tools_visibility, show_tools);
    show_node(&mut pause_node, &mut pause_visibility, show_pause);
    if show_pause {
        focus.set(*quit, FocusCause::Auto);
        cursor.slide_to(*quit);
    } else {
        focus.clear();
        cursor.recenter();
    }
}

fn quit(
    _: On<Activate>,
    control: Res<LocalControl>,
    mut session: ResMut<StructureSession>,
    mut next: ResMut<NextState<LocalScreen>>,
) {
    if *control != LocalControl::PauseMenu {
        return;
    }
    if session.draft.dirty {
        session.notice = "Unsaved changes. Open voxel tools to save or discard them.".into();
    } else {
        next.set(LocalScreen::Launcher);
    }
}

fn activate(
    event: On<Activate>,
    control: Res<LocalControl>,
    mut session: ResMut<StructureSession>,
    mut next: ResMut<NextState<LocalScreen>>,
    input: Single<&EditableText, With<JumpInput>>,
    buttons: Query<&Action>,
    registry: Res<AtomicVoxelRegistry>,
) {
    if !control.game_menu_open() || !matches!(*next, NextState::Unchanged) {
        return;
    }
    match *buttons.get(event.entity).expect("editor tool button") {
        Action::Save => {
            session.notice = match session.save() {
                Ok(()) => "Structure saved.".into(),
                Err(error) => error,
            };
        }
        Action::DiscardAndQuit => next.set(LocalScreen::Launcher),
        Action::CycleVoxel => {
            session.cycle_brush(&registry);
            session.notice.clear();
        }
        Action::ToggleDependency => {
            session.notice = session
                .toggle_dependency(&registry)
                .err()
                .unwrap_or_default();
        }
        Action::Step { axis, direction } => {
            if let Some(next) = step(&session, axis, direction) {
                session.origin[axis] = next;
            }
        }
        Action::Jump => session.notice = jump(&mut session, &input).err().unwrap_or_default(),
    }
}

fn toggle_cell(
    event: On<Activate>,
    control: Res<LocalControl>,
    next: Res<NextState<LocalScreen>>,
    cells: Query<&Cell>,
    mut session: ResMut<StructureSession>,
    mut coordinates: Query<&mut LocalCoordinate>,
) {
    if !control.game_menu_open() || !matches!(*next, NextState::Unchanged) {
        return;
    }
    let cell = *cells.get(event.entity).expect("voxel tool cell");
    if let Some(position) = cell_position(&session, cell) {
        session.notice = session
            .toggle(position, &mut coordinates)
            .err()
            .unwrap_or_default();
    }
}

fn sync_tools(
    session: Res<StructureSession>,
    registry: Res<AtomicVoxelRegistry>,
    mut labels: Query<(&Label, &mut Text)>,
    actions: Query<(Entity, &Action, Has<InteractionDisabled>)>,
    mut cells: Query<(
        Entity,
        &Cell,
        &mut Visibility,
        &mut Highlight,
        &AccessibleLabel,
    )>,
    mut commands: Commands,
) {
    if !session.is_changed() {
        return;
    }
    let edge = session.draft.bounds.as_ref()[0];
    for (label, mut text) in &mut labels {
        let value = match label {
            Label::Document => format!(
                "{} · Profile: {} · Edge {edge}{}",
                session.draft.name.as_ref(),
                session.draft.profile_name(),
                if session.draft.dirty {
                    " · Unsaved"
                } else {
                    ""
                }
            ),
            Label::Brush => {
                let voxel = registry
                    .definition(session.brush)
                    .expect("registered brush");
                let local = session
                    .draft
                    .local_id(session.brush)
                    .map(|id| format!("#{id}"))
                    .unwrap_or_else(|| "undeclared".into());
                format!("{} · {local}", voxel.name)
            }
            Label::Dependency => {
                if session.draft.local_id(session.brush).is_some() {
                    "Remove dependency".into()
                } else {
                    "Declare voxel".into()
                }
            }
            Label::CellId(cell) => cell_position(&session, *cell)
                .and_then(|position| session.draft.occupied.get(&position))
                .map(u32::to_string)
                .unwrap_or_default(),
            Label::Slice => {
                let [x, y, z] = session.origin;
                let last = |origin: i64| origin.saturating_add(SLICE_WIDTH - 1).min(edge - 1);
                format!("Y = {y}    X {x}–{}    Z {z}–{}", last(x), last(z))
            }
            Label::Notice => session.notice.clone(),
        };
        if text.0 != value {
            text.0 = value;
        }
    }
    for (entity, action, disabled) in &actions {
        let enabled = match *action {
            Action::Save | Action::DiscardAndQuit => session.draft.dirty,
            Action::Step { axis, direction } => step(&session, axis, direction).is_some(),
            Action::Jump | Action::ToggleDependency => true,
            Action::CycleVoxel => registry.entries().nth(1).is_some(),
        };
        set_button_enabled(&mut commands, entity, disabled, enabled);
    }
    for (entity, &cell, mut visibility, mut highlight, name) in &mut cells {
        let Some(position) = cell_position(&session, cell) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        let key = session.draft.occupied.get(&position);
        if highlight.selected != key.is_some() {
            highlight.selected = key.is_some();
        }
        let label = match key {
            Some(key) => format!("{position:?}: #{key} {}", session.draft.palette[key].0),
            None => format!("{position:?}: empty"),
        };
        if name.0 != label {
            commands.entity(entity).insert(AccessibleLabel(label));
        }
    }
}

fn tools_scene(font: Handle<Font>) -> impl Scene {
    let dependency_action = Action::ToggleDependency;
    let axes = [(0, "X −", "X +"), (1, "Y −", "Y +"), (2, "Z −", "Z +")];
    let navigation = axes
        .into_iter()
        .flat_map(|(axis, previous, next)| {
            [(-1, previous), (1, next)].map(|(direction, title)| {
                button(font.clone(), title, Action::Step { axis, direction })
            })
        })
        .collect::<Vec<_>>();
    let rows = (0..SLICE_WIDTH)
        .map(|z| slice_row(font.clone(), z))
        .collect::<Vec<_>>();
    bsn! {
        EditorTools
        GlobalZIndex(1)
        TabGroup
        Visibility::Hidden
        Node {
            display: Display::None, position_type: PositionType::Absolute, top: px(12), left: px(12), bottom: px(12),
            width: percent(56), max_width: px(660), flex_direction: FlexDirection::Column, row_gap: px(8),
            padding: {UiRect::all(px(12))}, border_radius: {BorderRadius::all(px(8))},
        }
        BackgroundColor(BACKGROUND)
        Children [
            @launcher_label_with_font(font.clone(), "World Structure Editor", 20.0)
            Pickable::IGNORE
            --
            Node { flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(4) }
            Children [
                @button(font.clone(), "Save", Action::Save)
                --
                @button(font.clone(), "Discard and Quit", Action::DiscardAndQuit)
            ]
            --
            Node { flex_wrap: FlexWrap::Wrap, column_gap: px(4), row_gap: px(4) }
            Children [ {navigation} ]
            --
            Node { column_gap: px(6), align_items: AlignItems::Center }
            Children [
                @FeathersTextInputContainer
                Node { min_width: px(0) }
                InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                Children [ @FeathersTextInput JumpInput AccessibleLabel("Coordinates (X Y Z)") ]
                --
                @button(font.clone(), "Jump to X Y Z", Action::Jump)
            ]
            --
            Node { align_items: AlignItems::Center, flex_wrap: FlexWrap::Wrap, column_gap: px(6) }
            Children [
                @button(font.clone(), "Next voxel", Action::CycleVoxel)
                --
                @label(font.clone(), Label::Brush)
                --
                @list_button("Toggle dependency")
                Node { min_height: px(32), padding: {UiRect::horizontal(px(8))} }
                dependency_action
                on(activate)
                Children [ @label(font.clone(), Label::Dependency) ]
            ]
            --
            @label(font, Label::Slice)
            --
            Node { flex_grow: 1.0, min_width: px(0), min_height: px(0), flex_direction: FlexDirection::Column, row_gap: px(2), overflow: {Overflow::scroll()} }
            ScrollArea
            Children [ {rows} ]
        ]
    }
}

fn slice_row(font: Handle<Font>, z: i64) -> impl Scene {
    let cells = (0..SLICE_WIDTH)
        .map(|x| {
            let cell = Cell(x, z);
            let cell_id = Label::CellId(cell);
            bsn! {
                @list_button("Voxel")
                cell
                Visibility::Hidden
                Node { width: px(24), height: px(24), border_radius: {BorderRadius::all(px(2))} }
                on(toggle_cell)
                Children [ @list_label(font.clone(), "", 12.0) cell_id ]
            }
        })
        .collect::<Vec<_>>();
    bsn! {
        Node { column_gap: px(2), flex_shrink: 0.0 }
        Pickable::IGNORE
        Children [ {cells} ]
    }
}

fn label(font: Handle<Font>, marker: Label) -> impl Scene {
    bsn! {
        @launcher_label_with_font(font, "", 15.0)
        TextLayout { linebreak: LineBreak::AnyCharacter }
        marker
        Pickable::IGNORE
    }
}

fn button(font: Handle<Font>, title: &'static str, action: Action) -> impl Scene {
    bsn! {
        @list_button(title)
        Node { min_height: px(32), padding: {UiRect::horizontal(px(8))}, overflow: {Overflow::clip()}, border_radius: {BorderRadius::all(px(4))} }
        action
        on(activate)
        Children [ @list_label(font, title, 15.0) ]
    }
}
