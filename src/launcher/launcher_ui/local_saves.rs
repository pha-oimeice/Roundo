use super::super::local_game::{LocalControl, LocalLogin, LocalScreen, start_local_player};
use super::{
    LauncherFont, LauncherRoot, SIDEBAR,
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
use roundo_infrastructure::user_config::{ConfigDirectory, LauncherEntryId, LocalSaveRecord};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SAVE_NAME: TextField = TextField {
    label: "Name",
    required: true,
};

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
                sync_loading_view.run_if(in_state(LocalScreen::Game)),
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
struct SaveForm;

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

pub(super) fn local_save_list_scene(font: Handle<Font>, emoji_font: Handle<Font>) -> impl Scene {
    let rows = ConfigDirectory::executable()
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
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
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
    form: Query<Entity, With<SaveForm>>,
    font: Res<LauncherFont>,
    add_button: Single<Entity, With<AddSaveButton>>,
    mut focus: ResMut<InputFocus>,
) {
    if let Ok(form) = form.single() {
        close_directory_form(&mut commands, &mut focus, form, *add_button);
    } else {
        commands
            .spawn_scene(save_form_scene(font.0.clone()))
            .insert(ChildOf(*slot));
    }
}

fn save_form_scene(font: Handle<Font>) -> impl Scene {
    let form = SAVE_NAME.create_scene(
        font,
        "Create a save",
        bsn! { AccessibleLabel("Save name") SaveNameInput on(update_create_button) },
        bsn! { on(cancel_save_form) },
        bsn! { CreateSaveButton on(create_save) },
    );
    bsn! { @{form} SaveForm }
}

fn update_create_button(
    event: On<TextEditChange>,
    input: Query<&EditableText, With<SaveNameInput>>,
    button: Single<(Entity, Has<InteractionDisabled>), With<CreateSaveButton>>,
    mut commands: Commands,
) {
    let text = input.get(event.event_target()).expect("save name input");
    let (button, disabled) = *button;
    set_button_enabled(
        &mut commands,
        button,
        disabled,
        SAVE_NAME.read(text).is_some(),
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
    form: Single<Entity, With<SaveForm>>,
    list: Single<Entity, With<SaveList>>,
    add_button: Single<Entity, With<AddSaveButton>>,
    font: Res<LauncherFont>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    let Some(name) = SAVE_NAME.read(&input) else {
        return;
    };
    let record = LocalSaveRecord {
        name,
        created_at: SystemTime::now(),
        play_time: Duration::ZERO,
    };
    let id = match ConfigDirectory::executable().create_launcher_entry(record.clone()) {
        Ok(id) => id,
        Err(error) => return feedback.report(DirectoryKind::Local, error),
    };
    feedback.clear(DirectoryKind::Local);
    commands
        .spawn_scene(save_row_scene(font.0.clone(), LocalSave { id, record }))
        .insert(ChildOf(*list));
    close_directory_form(&mut commands, &mut focus, *form, *add_button);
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
    bsn! {
        #SaveRow
        save
        SaveRowLabels { title: #SaveTitle, runtime: #SaveRuntime }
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
                @directory_row_action_scene()
                SaveRowAction(#SaveRow)
                on(load_save)
                Children [ @caption("Load") Pickable::IGNORE ]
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
                @launcher_label_with_font(font.clone(), "Size: Not available (no save file)", 16.0)
                --
                Node { justify_content: JustifyContent::FlexEnd, flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(8) }
                Children [
                    @directory_detail_button_scene(font.clone(), "Load as Root", ButtonVariant::Primary)
                    SaveRowAction(#SaveRow)
                    LoadAsRoot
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
            ConfigDirectory::executable().remove_launcher_entry::<LocalSaveRecord>(save.id)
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
    saves: Query<(), With<LocalSave>>,
    profile: SelectedProfileIdentity,
    session: Res<LocalSession>,
    mut feedback: ResMut<DirectoryFeedback>,
    mut commands: Commands,
) {
    let (action, as_root, visible) = actions.get(event.entity).expect("load save button");
    let row = action.0;
    if !visible.get() || session.0.is_some() || !saves.contains(row) {
        return;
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
        if world.resource::<LocalSession>().0.is_some() {
            return;
        }
        let Some(save_id) = world.get::<LocalSave>(row).map(|save| save.id) else {
            return;
        };
        start_local_player(world, save_id, login);
        world
            .resource_mut::<DirectoryFeedback>()
            .clear(DirectoryKind::Local);
        world.resource_mut::<LocalSession>().0 = Some(ActiveLocalSave {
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
            @launcher_label_with_font(font.clone(), "Generating terrain…", 16.0)
            --
            @FeathersButton { @caption: bsn! { @caption("Back to Launcher") } }
            InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
            AutoFocus
            on(return_to_launcher)
        ]
    });
}

pub(super) fn return_to_launcher(_: On<Activate>, mut next: ResMut<NextState<LocalScreen>>) {
    next.set(LocalScreen::Launcher);
}

fn sync_loading_view(
    control: Res<LocalControl>,
    mut loading: Single<(&mut Node, &mut Visibility), With<LocalLoadingView>>,
) {
    if control.is_changed() && *control != LocalControl::Loading {
        loading.0.display = Display::None;
        *loading.1 = Visibility::Hidden;
    }
}

fn restore_launcher(
    mut session: ResMut<LocalSession>,
    mut saves: Query<&mut LocalSave>,
    mut launcher: Single<(&mut Node, &mut Visibility), With<LauncherRoot>>,
    loading: Single<Entity, With<LocalLoadingView>>,
    add_button: Single<Entity, With<AddSaveButton>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    commands.entity(*loading).despawn();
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
    ConfigDirectory::executable().update_launcher_entry(save.id, |record: &mut LocalSaveRecord| {
        record.play_time = record
            .play_time
            .checked_add(elapsed)
            .ok_or_else(|| "save play time is out of range".to_owned())?;
        Ok(())
    })
}
