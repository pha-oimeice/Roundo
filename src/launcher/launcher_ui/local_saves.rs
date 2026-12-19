use super::super::attribute_library::AttributeLibrary;
use super::super::local_game::{
    LocalControl, LocalLogin, LocalScreen, LocalSpawnError, install_save_terrain,
    start_local_player,
};
use super::{
    LauncherFont, LauncherMenu, LauncherPane, LauncherRoot, SIDEBAR,
    directory::{
        DirectoryFeedback, DirectoryIndicator, DirectoryKind, directory_detail_button_scene,
        directory_row_action_scene, directory_row_details_scene, directory_row_scene,
        directory_row_title_scene, directory_scene, sync_directory_row_visibility,
    },
    form::{TextField, close_directory_form},
    highlight::set_button_enabled,
    launcher_label_with_font,
    profiles::SelectedProfileIdentity,
    search::{SearchQuery, search_field_scene},
    show_node,
};
use bevy::{
    app::{AppExit, OnAppExitSystems},
    ecs::template::FromTemplate,
    feathers::{
        controls::{ButtonVariant, FeathersButton},
        display::caption,
        font_styles::InheritableFont,
    },
    input_focus::{AutoFocus, FocusCause, FocusLost, InputFocus, tab_navigation::TabGroup},
    prelude::*,
    scene::Scene,
    text::{EditableText, TextEditChange},
    ui::InteractionDisabled,
    ui_widgets::Activate,
};
use chrono::{DateTime, Utc};
use roundo_infrastructure::user_config::{
    LauncherEntryId, LocalSaveRecord, LocalTerrainAlgorithm, SaveDirectory,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SAVE_NAME: TextField = TextField {
    label: "Name",
    required: true,
};
const INVALID_TERRAIN: &str = "Invalid save: terrain_algorithm is missing or invalid.";

pub(super) struct LocalSavesPlugin;

impl Plugin for LocalSavesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LocalSession>()
            .add_systems(
                Update,
                sync_save_rows.run_if(in_state(LocalScreen::Launcher)),
            )
            .add_systems(OnEnter(LocalScreen::Game), show_loading_view)
            .add_systems(
                Update,
                dismiss_loading_view_when_ready.run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(OnExit(LocalScreen::Game), restore_launcher)
            .add_systems(Last, save_session_on_app_exit.in_set(OnAppExitSystems));
    }
}

#[derive(Clone, Component)]
struct LocalSave {
    id: LauncherEntryId,
    record: LocalSaveRecord,
}

struct ActiveLocalSave {
    // Retain the save's own static snapshot; point calculations are not part of the launcher.
    _attributes: roundo_attribute::AttributeGraph,
    row: Entity,
    started_at: Instant,
}

#[derive(Resource, Default)]
struct LocalSession(Option<ActiveLocalSave>);

#[derive(Clone, Component, Default)]
struct SaveFilterInput;

#[derive(Component, FromTemplate)]
struct SaveRowLabels {
    title: Entity,
    runtime: Entity,
    terrain: Entity,
    load: Entity,
    load_label: Entity,
    load_as_root: Entity,
}

#[derive(Component, FromTemplate)]
struct RenameInput(Entity);

#[derive(Clone, Component, Default)]
struct SaveList;

#[derive(Clone, Component, Default)]
struct AddSaveButton;

#[derive(Clone, Component, Default)]
struct SaveFormSlot;

#[derive(Clone, Component, Default)]
struct SaveForm {
    terrain: Option<LocalTerrainAlgorithm>,
    attributes: Option<String>,
}

impl SaveForm {
    fn read(&self, input: &EditableText) -> Option<(String, LocalTerrainAlgorithm, &str)> {
        Some((SAVE_NAME.read(input)?, self.terrain?, self.attributes.as_deref()?))
    }
}

#[derive(Clone, Component)]
struct AttributeOption(String);

#[derive(Clone, Component, Default)]
struct AttributeCaption;

#[derive(Clone, Component, Default)]
struct TerrainPickerButton;

#[derive(Clone, Component, Default)]
struct TerrainPickerCaption;

#[derive(Clone, Component, Default)]
struct TerrainPickerList;

#[derive(Clone, Component)]
struct TerrainOption(LocalTerrainAlgorithm);

#[derive(Clone, Component, Default)]
struct SaveNameInput;

#[derive(Clone, Component, Default)]
struct CreateSaveButton;

#[derive(Component, FromTemplate)]
struct SaveRowAction(Entity);

#[derive(Clone, Component, Default)]
struct LoadAsRoot;

#[derive(Clone, Component, Default)]
struct LocalLoadingView;

#[derive(Clone, Component, Default)]
struct LocalLoadingStatus;

pub(super) fn local_save_list_scene(font: Handle<Font>, emoji_font: Handle<Font>) -> impl Scene {
    let rows = SaveDirectory::executable()
        .load_launcher_entries::<LocalSaveRecord>()
        .unwrap_or_else(|error| panic!("{error}"))
        .into_iter()
        .map(|(id, record)| save_row_scene(font.clone(), LocalSave { id, record }))
        .collect::<Vec<_>>();
    directory_scene(
        DirectoryKind::Local,
        font.clone(),
        bsn! { SaveList Children [ {rows} ] },
        bsn! {
            AddSaveButton
            @FeathersButton { @caption: bsn! { @caption("+") } }
            AccessibleLabel("Create a save")
            on(toggle_save_form)
        },
        bsn! { SaveFormSlot },
        search_field_scene(
            font,
            emoji_font,
            "Filter saves by name",
            bsn! { SaveFilterInput },
        ),
    )
}

fn sync_save_rows(
    filter: Single<(Entity, Ref<SearchQuery>), With<SaveFilterInput>>,
    mut rows: Query<(
        Entity,
        Ref<LocalSave>,
        &SaveRowLabels,
        &mut Node,
        &mut Visibility,
    )>,
    mut labels: Query<&mut Text>,
    load_buttons: Query<Has<InteractionDisabled>, With<SaveRowAction>>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let (filter_input, filter) = filter.into_inner();
    for (row, save, fields, mut node, mut visibility) in &mut rows {
        if save.is_changed() {
            labels
                .get_mut(fields.title)
                .expect("save title")
                .0
                .clone_from(&save.record.name);
            labels.get_mut(fields.runtime).expect("save runtime").0 =
                runtime_label(save.record.play_time);
            let algorithm = save.record.terrain_algorithm;
            labels.get_mut(fields.terrain).expect("save terrain").0 = save_terrain_label(algorithm);
            labels
                .get_mut(fields.load_label)
                .expect("save load label")
                .0 = load_button_label(algorithm).into();
            for button in [fields.load, fields.load_as_root] {
                set_button_enabled(
                    &mut commands,
                    button,
                    load_buttons.get(button).expect("save load button"),
                    algorithm.is_some(),
                );
            }
        } else if !filter.is_changed() {
            continue;
        }

        sync_directory_row_visibility(
            row,
            &mut node,
            &mut visibility,
            filter.matches(&save.record.name),
            filter_input,
            &parents,
            &mut focus,
        );
    }
}

fn toggle_save_form(
    _: On<Activate>,
    mut commands: Commands,
    slot: Single<Entity, With<SaveFormSlot>>,
    attributes: Res<AttributeLibrary>,
    form: Query<Entity, With<SaveForm>>,
    font: Res<LauncherFont>,
    add_button: Single<Entity, With<AddSaveButton>>,
    mut focus: ResMut<InputFocus>,
) {
    if let Ok(form) = form.single() {
        close_directory_form(&mut commands, &mut focus, form, *add_button);
    } else {
        commands
            .spawn_scene(save_form_scene(font.0.clone(), &attributes))
            .insert(ChildOf(*slot));
    }
}

fn save_form_scene(font: Handle<Font>, attributes: &AttributeLibrary) -> impl Scene + use<> {
    let terrain = terrain_picker_scene(font.clone());
    let options = attributes
        .profiles
        .names()
        .1
        .map(|name| {
            let option = AttributeOption(name.to_owned());
            let label = name.to_owned();
            bsn! {
                @FeathersButton { @caption: bsn! { @caption(label) } }
                option
                on(select_attribute_profile)
            }
        })
        .collect::<Vec<_>>();
    let attribute_font = font.clone();
    let form = SAVE_NAME.create_scene(
        font,
        "Create a save",
        bsn! { AccessibleLabel("Save name") SaveNameInput on(update_create_button) },
        bsn_list! {
            @{terrain}
            --
            @launcher_label_with_font(attribute_font.clone(), "Select attribute profile*", 16.0)
            AttributeCaption
            --
            Node { flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(6) }
            InheritableFont { font: {attribute_font.clone()}, font_size: FontSize::Px(16.0) }
            Children [ {options} ]
        },
        bsn! { on(cancel_save_form) },
        bsn! { CreateSaveButton on(create_save) },
    );
    bsn! { @{form} SaveForm }
}

fn select_attribute_profile(
    event: On<Activate>,
    options: Query<(&AttributeOption, &InheritedVisibility)>,
    mut form: Single<&mut SaveForm>,
    mut caption: Single<&mut Text, With<AttributeCaption>>,
    input: Single<&EditableText, With<SaveNameInput>>,
    button: Single<(Entity, Has<InteractionDisabled>), With<CreateSaveButton>>,
    mut commands: Commands,
) {
    let Ok((option, visible)) = options.get(event.entity) else {
        return;
    };
    if !visible.get() {
        return;
    }
    form.attributes = Some(option.0.clone());
    caption.0 = format!("Attribute profile: {}", option.0);
    let (button, disabled) = *button;
    set_button_enabled(
        &mut commands,
        button,
        disabled,
        form.read(&input).is_some(),
    );
}

fn terrain_algorithm_label(algorithm: LocalTerrainAlgorithm) -> &'static str {
    match algorithm {
        LocalTerrainAlgorithm::Superflat => "Superflat",
        LocalTerrainAlgorithm::InfiniteSpheres => "Infinite Spheres",
        LocalTerrainAlgorithm::Maze => "3D Maze",
    }
}

fn terrain_algorithm_caption(algorithm: LocalTerrainAlgorithm) -> String {
    format!("PTG: {}", terrain_algorithm_label(algorithm))
}

fn terrain_picker_scene(font: Handle<Font>) -> impl Scene {
    let choices = LocalTerrainAlgorithm::ALL
        .into_iter()
        .map(|algorithm| {
            let option = TerrainOption(algorithm);
            let label = terrain_algorithm_label(algorithm);
            bsn! {
                @FeathersButton { @caption: bsn! { @caption(label) } }
                option
                on(select_terrain_algorithm)
            }
        })
        .collect::<Vec<_>>();
    bsn! {
        Node { flex_direction: FlexDirection::Column, row_gap: px(8) }
        InheritableFont { font: font, font_size: FontSize::Px(16.0) }
        Children [
            @FeathersButton
            TerrainPickerButton
            on(toggle_terrain_picker)
            Children [ TerrainPickerCaption @caption("Select PTG algorithm*") Pickable::IGNORE ]
            --
            TerrainPickerList
            Visibility::Hidden
            Node { display: Display::None, flex_direction: FlexDirection::Column, row_gap: px(4) }
            Children [ {choices} ]
        ]
    }
}

fn toggle_terrain_picker(
    _: On<Activate>,
    list: Single<(&mut Node, &mut Visibility), With<TerrainPickerList>>,
) {
    let (mut node, mut visibility) = list.into_inner();
    let show = node.display == Display::None;
    show_node(&mut node, &mut visibility, show);
}

fn select_terrain_algorithm(
    event: On<Activate>,
    options: Query<(&TerrainOption, &InheritedVisibility)>,
    mut form: Single<&mut SaveForm>,
    mut caption: Single<&mut Text, With<TerrainPickerCaption>>,
    list: Single<(&mut Node, &mut Visibility), With<TerrainPickerList>>,
    picker: Single<Entity, With<TerrainPickerButton>>,
    input: Single<&EditableText, With<SaveNameInput>>,
    create_button: Single<(Entity, Has<InteractionDisabled>), With<CreateSaveButton>>,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
) {
    let (&TerrainOption(algorithm), visible) = options.get(event.entity).expect("terrain option");
    let (mut node, mut visibility) = list.into_inner();
    if !visible.get() || node.display == Display::None {
        return;
    }
    form.terrain = Some(algorithm);
    caption.0 = terrain_algorithm_caption(algorithm);
    show_node(&mut node, &mut visibility, false);
    focus.set(*picker, FocusCause::Auto);
    let (button, disabled) = *create_button;
    set_button_enabled(
        &mut commands,
        button,
        disabled,
        form.read(&input).is_some(),
    );
}

fn update_create_button(
    event: On<TextEditChange>,
    input: Query<&EditableText, With<SaveNameInput>>,
    form: Single<&SaveForm>,
    button: Single<(Entity, Has<InteractionDisabled>), With<CreateSaveButton>>,
    mut commands: Commands,
) {
    let text = input.get(event.event_target()).expect("save name input");
    let (button, disabled) = *button;
    set_button_enabled(
        &mut commands,
        button,
        disabled,
        form.read(text).is_some(),
    );
}

fn cancel_save_form(
    _: On<Activate>,
    mut commands: Commands,
    form: Single<Entity, With<SaveForm>>,
    add_button: Single<Entity, With<AddSaveButton>>,
    mut focus: ResMut<InputFocus>,
) {
    close_directory_form(&mut commands, &mut focus, *form, *add_button);
}

fn create_save(
    _: On<Activate>,
    input: Single<&EditableText, With<SaveNameInput>>,
    form: Single<(Entity, &SaveForm)>,
    attributes: Res<AttributeLibrary>,
    list: Single<Entity, With<SaveList>>,
    add_button: Single<Entity, With<AddSaveButton>>,
    font: Res<LauncherFont>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    let (form, selection) = *form;
    let Some((name, terrain_algorithm, profile)) = selection.read(&input) else {
        return;
    };
    let snapshot = match attributes.snapshot(profile) {
        Ok(snapshot) => snapshot,
        Err(error) => return feedback.report(DirectoryKind::Local, error),
    };
    let record = LocalSaveRecord {
        name,
        attribute_graph: Some(snapshot),
        created_at: SystemTime::now(),
        play_time: Duration::ZERO,
        terrain_algorithm: Some(terrain_algorithm),
    };
    let id = match SaveDirectory::executable().create_launcher_entry(record.clone()) {
        Ok(id) => id,
        Err(error) => return feedback.report(DirectoryKind::Local, error),
    };
    feedback.clear(DirectoryKind::Local);
    commands
        .spawn_scene(save_row_scene(font.0.clone(), LocalSave { id, record }))
        .insert(ChildOf(*list));
    close_directory_form(&mut commands, &mut focus, form, *add_button);
}

fn runtime_label(runtime: Duration) -> String {
    let seconds = runtime.as_secs();
    format!(
        "Play time: {:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn save_terrain_label(algorithm: Option<LocalTerrainAlgorithm>) -> String {
    algorithm.map_or_else(|| INVALID_TERRAIN.into(), terrain_algorithm_caption)
}

fn load_button_label(algorithm: Option<LocalTerrainAlgorithm>) -> &'static str {
    if algorithm.is_some() { "Load" } else { "Invalid" }
}

fn save_row_scene(font: Handle<Font>, save: LocalSave) -> impl Scene {
    let name = save.record.name.clone();
    let rename = SAVE_NAME.rename_scene(font.clone(), &name, "Save name");
    let created_at = save
        .record
        .created_at
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| {
            DateTime::<Utc>::from_timestamp(
                duration.as_secs().try_into().ok()?,
                duration.subsec_nanos(),
            )
        });
    let created = created_at.map_or_else(
        || "Created: Out of range".to_owned(),
        |time| format!("Created: {}", time.format("%Y-%m-%d %H:%M:%S UTC")),
    );
    let runtime = runtime_label(save.record.play_time);
    let algorithm = save.record.terrain_algorithm;
    let terrain = save_terrain_label(algorithm);
    let load_label = load_button_label(algorithm);
    let invalid = algorithm.is_none();
    bsn! {
        #SaveRow
        save
        SaveRowLabels {
            title: #SaveTitle, runtime: #SaveRuntime, terrain: #SaveTerrain,
            load: #Load, load_label: #LoadLabel, load_as_root: #LoadAsRoot,
        }
        @directory_row_scene()
        Children [
            Node { column_gap: px(8) }
            Children [
                @directory_row_title_scene(#SaveRow, #SaveDetails)
                DirectoryIndicator(#ExpansionIndicator)
                Children [
                    #SaveTitle
                    @launcher_label_with_font(font.clone(), name, 18.0)
                    Pickable::IGNORE
                    --
                    #ExpansionIndicator
                    @launcher_label_with_font(font.clone(), "+", 18.0)
                    Pickable::IGNORE
                ]
                --
                #Load
                @directory_row_action_scene()
                SaveRowAction(#SaveRow)
                @{invalid.then(|| bsn! { InteractionDisabled })}
                on(load_save)
                Children [ #LoadLabel @caption(load_label) Pickable::IGNORE ]
            ]
            --
            #SaveDetails
            @directory_row_details_scene()
            Children [
                @{rename}
                RenameInput(#SaveRow)
                on(rename_save)
                --
                @launcher_label_with_font(font.clone(), created, 16.0)
                --
                #SaveRuntime
                @launcher_label_with_font(font.clone(), runtime, 16.0)
                --
                #SaveTerrain
                @launcher_label_with_font(font.clone(), terrain, 16.0)
                --
                @launcher_label_with_font(font.clone(), "Size: Not available (no save file)", 16.0)
                --
                Node { justify_content: JustifyContent::FlexEnd, flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(8) }
                Children [
                    #LoadAsRoot
                    @directory_detail_button_scene(font.clone(), "Load as Root", ButtonVariant::Primary)
                    SaveRowAction(#SaveRow)
                    LoadAsRoot
                    @{invalid.then(|| bsn! { InteractionDisabled })}
                    on(load_save)
                    --
                    @directory_detail_button_scene(font.clone(), "Delete", ButtonVariant::Normal)
                    SaveRowAction(#SaveRow)
                    on(delete_save)
                ]
            ]
        ]
    }
}

fn rename_save(
    event: On<FocusLost>,
    editors: Query<&RenameInput>,
    mut inputs: Query<&mut EditableText>,
    mut saves: Query<&mut LocalSave>,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    let editor = editors.get(event.entity).expect("save name editor");
    let mut input = inputs
        .get_mut(event.original_event_target())
        .expect("save name input");
    let mut save = saves.get_mut(editor.0).expect("save row for rename");
    if let Some(record) = SAVE_NAME.commit_rename(
        &mut input,
        save.id,
        &save.record.name,
        |record: &mut LocalSaveRecord| &mut record.name,
        &mut feedback,
        DirectoryKind::Local,
    ) {
        save.record = record;
    }
}

fn delete_save(
    event: On<Activate>,
    actions: Query<&SaveRowAction>,
    saves: Query<&LocalSave>,
    session: Res<LocalSession>,
    add_button: Single<Entity, With<AddSaveButton>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    let row = actions.get(event.entity).expect("delete save button").0;
    if session.0.is_none()
        && let Ok(save) = saves.get(row)
    {
        if let Err(error) =
            SaveDirectory::executable().remove_launcher_entry::<LocalSaveRecord>(save.id)
        {
            return feedback.report(DirectoryKind::Local, error);
        }
        feedback.clear(DirectoryKind::Local);
        focus.set(*add_button, FocusCause::Auto);
        commands.entity(row).try_despawn();
    }
}

fn load_save(
    event: On<Activate>,
    actions: Query<(&SaveRowAction, Has<LoadAsRoot>, &InheritedVisibility)>,
    saves: Query<&LocalSave>,
    profile: SelectedProfileIdentity,
    menu: Res<LauncherMenu>,
    session: Res<LocalSession>,
    mut feedback: ResMut<DirectoryFeedback>,
    mut commands: Commands,
) {
    let (action, as_root, visible) = actions.get(event.entity).expect("load save button");
    let row = action.0;
    if !visible.get() || *menu != LauncherMenu::Right(LauncherPane::Start) || session.0.is_some() {
        return;
    }
    let Ok(save) = saves.get(row) else { return };
    if save.record.terrain_algorithm.is_none() {
        return feedback.report(DirectoryKind::Local, INVALID_TERRAIN.into());
    }
    let login = if as_root {
        LocalLogin::Root
    } else if let Some((id, name)) = profile.resolve() {
        LocalLogin::Profile {
            id,
            name: name.to_owned(),
        }
    } else {
        return feedback.report(
            DirectoryKind::Local,
            "Select a Profile before loading, or use Load as Root.".into(),
        );
    };
    commands.queue(move |world: &mut World| {
        if *world.resource::<LauncherMenu>() != LauncherMenu::Right(LauncherPane::Start)
            || world.resource::<LocalSession>().0.is_some()
            || !matches!(*world.resource::<NextState<LocalScreen>>(), NextState::Unchanged)
        {
            return;
        }
        let Some(save) = world.get::<LocalSave>(row) else {
            return;
        };
        let (save_id, listed_algorithm) = (save.id, save.record.terrain_algorithm);
        if listed_algorithm.is_none() {
            return;
        }
        let current = match SaveDirectory::executable().load_launcher_entry::<LocalSaveRecord>(save_id) {
            Ok(record) => record,
            Err(error) => {
                return world
                    .resource_mut::<DirectoryFeedback>()
                    .report(DirectoryKind::Local, error);
            }
        };
        let Some(terrain_algorithm) = current.terrain_algorithm else {
            world
                .get_mut::<LocalSave>(row)
                .expect("save row")
                .record
                .terrain_algorithm = None;
            return world
                .resource_mut::<DirectoryFeedback>()
                .report(DirectoryKind::Local, INVALID_TERRAIN.into());
        };
        if listed_algorithm != Some(terrain_algorithm) {
            return world.resource_mut::<DirectoryFeedback>().report(
                DirectoryKind::Local,
                "Terrain algorithm changed on disk; reopen the launcher before loading.".into(),
            );
        }
        let attributes = match world.resource::<AttributeLibrary>().open_snapshot(&current) {
            Ok(attributes) => attributes,
            Err(error) => {
                return world
                    .resource_mut::<DirectoryFeedback>()
                    .report(DirectoryKind::Local, error);
            }
        };
        if let Err(error) = start_local_player(world, save_id, login) {
            return world
                .resource_mut::<DirectoryFeedback>()
                .report(DirectoryKind::Local, error);
        }
        install_save_terrain(world, save_id, terrain_algorithm);
        world
            .resource_mut::<DirectoryFeedback>()
            .clear(DirectoryKind::Local);
        world.resource_mut::<LocalSession>().0 = Some(ActiveLocalSave {
            _attributes: attributes,
            row,
            started_at: Instant::now(),
        });
        world
            .resource_mut::<NextState<LocalScreen>>()
            .set(LocalScreen::Game);
    });
}

fn show_loading_view(
    session: Res<LocalSession>,
    saves: Query<&LocalSave>,
    mut launcher: Single<(&mut Node, &mut Visibility), With<LauncherRoot>>,
    font: Res<LauncherFont>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let active_save = session
        .0
        .as_ref()
        .expect("game view requires a selected local save");
    let save = saves
        .get(active_save.row)
        .expect("active local save must still exist");
    launcher.0.display = Display::None;
    *launcher.1 = Visibility::Hidden;
    focus.clear();

    let title = format!("Current save: {}", save.record.name);
    let font = font.0.clone();
    commands.spawn_scene(bsn! {
        LocalLoadingView
        TabGroup
        Node { position_type: PositionType::Absolute, top: px(24), right: px(24), flex_direction: FlexDirection::Column, row_gap: px(8), padding: {UiRect::all(px(12))} }
        BackgroundColor(SIDEBAR)
        Children [
            @launcher_label_with_font(font.clone(), title, 18.0)
            --
            @launcher_label_with_font(font.clone(), "Loading terrain and player model…", 16.0)
            LocalLoadingStatus
            --
            @FeathersButton { @caption: bsn! { @caption("Back to Launcher") } }
            InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
            AutoFocus
            on(cancel_loading)
        ]
    })
    .insert(DespawnOnExit(LocalScreen::Game));
}

fn cancel_loading(
    _: On<Activate>,
    control: Res<LocalControl>,
    mut next: ResMut<NextState<LocalScreen>>,
) {
    if *control == LocalControl::Loading {
        next.set(LocalScreen::Launcher);
    }
}

pub(super) fn return_to_launcher(_: On<Activate>, mut next: ResMut<NextState<LocalScreen>>) {
    next.set(LocalScreen::Launcher);
}

fn dismiss_loading_view_when_ready(
    control: Res<LocalControl>,
    spawn_error: Option<Res<LocalSpawnError>>,
    loading: Option<Single<Entity, With<LocalLoadingView>>>,
    status: Option<Single<&mut Text, With<LocalLoadingStatus>>>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let Some(loading) = loading else { return };
    if *control == LocalControl::Loading {
        if let (Some(error), Some(mut status)) = (spawn_error, status)
            && status.0 != error.0
        {
            status.0.clone_from(&error.0);
        }
        return;
    }
    if let Some(focused) = focus.get()
        && (focused == *loading || parents.iter_ancestors(focused).any(|parent| parent == *loading))
    {
        focus.clear();
    }
    commands.entity(*loading).despawn();
}

fn restore_launcher(
    mut session: ResMut<LocalSession>,
    mut saves: Query<&mut LocalSave>,
    mut launcher: Single<(&mut Node, &mut Visibility), With<LauncherRoot>>,
    add_button: Single<Entity, With<AddSaveButton>>,
    mut focus: ResMut<InputFocus>,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    if let Some(active) = session.0.take() {
        let mut save = saves.get_mut(active.row).expect("active local save");
        match save_play_time(&active, &save) {
            Ok(record) => {
                save.record = record;
                feedback.clear(DirectoryKind::Local);
            }
            Err(error) => feedback.report(DirectoryKind::Local, error),
        }
    }
    launcher.0.display = Display::Flex;
    *launcher.1 = Visibility::Inherited;
    focus.set(*add_button, FocusCause::Auto);
}

fn save_session_on_app_exit(
    mut exit: MessageReader<AppExit>,
    mut session: ResMut<LocalSession>,
    saves: Query<&LocalSave>,
) {
    if exit.read().last().is_some()
        && let Some(active) = session.0.take()
    {
        let save = saves.get(active.row).expect("active local save");
        if let Err(error) = save_play_time(&active, save) {
            error!("{error}");
        }
    }
}

fn save_play_time(active: &ActiveLocalSave, save: &LocalSave) -> Result<LocalSaveRecord, String> {
    let elapsed = active.started_at.elapsed();
    SaveDirectory::executable().update_launcher_entry(save.id, |record: &mut LocalSaveRecord| {
        record.play_time = record
            .play_time
            .checked_add(elapsed)
            .ok_or_else(|| "save play time is out of range".to_owned())?;
        Ok(())
    })
}
