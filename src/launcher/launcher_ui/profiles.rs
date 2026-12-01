use super::{
    LauncherFont,
    directory::{
        DirectoryFeedback, DirectoryKind, directory_detail_button_scene,
        directory_row_action_scene, directory_row_details_scene, directory_row_scene,
        directory_row_title_scene, directory_scene, sync_directory_row_visibility,
    },
    form::{TextField, close_directory_form},
    highlight::set_button_enabled,
    launcher_label_with_font,
    search::{SearchQuery, search_field_scene},
};
use bevy::{
    camera::visibility::VisibilitySystems,
    ecs::{system::SystemParam, template::FromTemplate},
    feathers::{
        controls::{ButtonVariant, FeathersButton},
        display::caption,
    },
    input_focus::{FocusCause, FocusLost, InputFocus},
    prelude::*,
    scene::Scene,
    text::{EditableText, TextEditChange},
    ui::InteractionDisabled,
    ui_widgets::Activate,
};
use roundo_infrastructure::user_config::{ConfigDirectory, LauncherEntryId, ProfileRecord};

const PROFILE_NAME: TextField = TextField {
    label: "Name",
    required: true,
};
const HIDDEN_UUID: &str = "UUID: click to reveal";
pub(super) const GUEST_NAME: &str = "Guest";

pub(super) struct ProfilesPlugin;

impl Plugin for ProfilesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (filter_profiles, sync_profile_selection, sync_selected_name),
        )
        .add_systems(
            PostUpdate,
            hide_closed_uuids.after(VisibilitySystems::VisibilityPropagate),
        );
    }
}

#[derive(Clone, Component, Default)]
struct ProfileList;

#[derive(Clone, Component, Default)]
struct ProfileSearch;

#[derive(Clone, Component, Default)]
struct AddProfile;

#[derive(Clone, Component, Default)]
struct ProfileFormSlot;

#[derive(Clone, Component, Default)]
struct ProfileForm;

#[derive(Clone, Component, Default)]
struct ProfileName;

#[derive(Clone, Component, Default)]
struct SubmitProfile;

#[derive(Resource)]
struct SelectedProfile(Option<LauncherEntryId>);

#[derive(SystemParam)]
pub(super) struct SelectedProfileIdentity<'w, 's> {
    selected: Res<'w, SelectedProfile>,
    rows: Query<'w, 's, &'static ProfileRow>,
}

impl SelectedProfileIdentity<'_, '_> {
    pub(super) fn resolve(&self) -> Option<(LauncherEntryId, &str)> {
        let id = self.selected.0?;
        self.rows
            .iter()
            .find(|row| row.id == id)
            .map(|row| (id, row.record.name.as_str()))
    }
}

#[derive(Clone, Component, Default)]
pub(super) struct SelectedProfileName;

#[derive(Clone, Component)]
struct ProfileRow {
    id: LauncherEntryId,
    record: ProfileRecord,
}

#[derive(Component, FromTemplate)]
struct ProfileTitle(Entity);

#[derive(Component, FromTemplate)]
struct ProfileRename(Entity);

#[derive(Component, FromTemplate)]
struct DeleteProfile(Entity);

#[derive(Component, FromTemplate)]
struct SelectProfile {
    row: Entity,
    label: Entity,
}

#[derive(Clone, Component)]
struct RevealUuid {
    id: LauncherEntryId,
    revealed: bool,
}

#[derive(Component, FromTemplate)]
struct UuidLabel(Entity);

pub(super) fn profile_list_scene(
    world: &mut World,
    font: Handle<Font>,
    emoji: Handle<Font>,
) -> impl Scene + use<> {
    let (profiles, selected) = ConfigDirectory::executable()
        .load_profiles()
        .unwrap_or_else(|error| panic!("{error}"));
    world.insert_resource(SelectedProfile(selected));
    let rows = profiles
        .into_iter()
        .map(|(id, profile)| profile_row_scene(font.clone(), id, profile))
        .collect::<Vec<_>>();
    directory_scene(
        DirectoryKind::Profile,
        font.clone(),
        bsn! { ProfileList Children [ {rows} ] },
        bsn! {
            @FeathersButton { @caption: bsn! { @caption("+") } }
            AccessibleLabel("Create a profile")
            AddProfile
            on(toggle_form)
        },
        bsn! { ProfileFormSlot },
        search_field_scene(
            font,
            emoji,
            "Filter profiles by name",
            bsn! { ProfileSearch },
        ),
    )
}

fn toggle_form(
    _: On<Activate>,
    form: Option<Single<Entity, With<ProfileForm>>>,
    slot: Single<Entity, With<ProfileFormSlot>>,
    add: Single<Entity, With<AddProfile>>,
    font: Res<LauncherFont>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if let Some(form) = form {
        close_directory_form(&mut commands, &mut focus, *form, *add);
    } else {
        commands
            .spawn_scene(form_scene(font.0.clone()))
            .insert(ChildOf(*slot));
    }
}

fn form_scene(font: Handle<Font>) -> impl Scene {
    let form = PROFILE_NAME.create_scene(
        font,
        "Create a profile",
        bsn! { AccessibleLabel("Profile name") ProfileName on(update_submit) },
        (),
        bsn! { on(cancel_form) },
        bsn! { SubmitProfile on(create_profile) },
    );
    bsn! { @{form} ProfileForm }
}

fn update_submit(
    _: On<TextEditChange>,
    name: Single<&EditableText, With<ProfileName>>,
    button: Single<(Entity, Has<InteractionDisabled>), With<SubmitProfile>>,
    mut commands: Commands,
) {
    let (button, disabled) = *button;
    set_button_enabled(
        &mut commands,
        button,
        disabled,
        PROFILE_NAME.read(&name).is_some(),
    );
}

fn cancel_form(
    _: On<Activate>,
    form: Single<Entity, With<ProfileForm>>,
    add: Single<Entity, With<AddProfile>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    close_directory_form(&mut commands, &mut focus, *form, *add);
}

fn create_profile(
    _: On<Activate>,
    name: Single<&EditableText, With<ProfileName>>,
    form: Single<Entity, With<ProfileForm>>,
    list: Single<Entity, With<ProfileList>>,
    add: Single<Entity, With<AddProfile>>,
    font: Res<LauncherFont>,
    mut feedback: ResMut<DirectoryFeedback>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let Some(name) = PROFILE_NAME.read(&name) else {
        return;
    };
    let profile = ProfileRecord { name };
    let id = match ConfigDirectory::executable().create_launcher_entry(profile.clone()) {
        Ok(id) => id,
        Err(error) => return feedback.report(DirectoryKind::Profile, error),
    };
    feedback.clear(DirectoryKind::Profile);
    commands
        .spawn_scene(profile_row_scene(font.0.clone(), id, profile))
        .insert(ChildOf(*list));
    close_directory_form(&mut commands, &mut focus, *form, *add);
}

fn profile_row_scene(
    font: Handle<Font>,
    id: LauncherEntryId,
    profile: ProfileRecord,
) -> impl Scene {
    let name = profile.name.clone();
    let row = ProfileRow {
        id,
        record: profile,
    };
    let rename = PROFILE_NAME.rename_scene(font.clone(), &name, "Profile name");
    let reveal = RevealUuid {
        id,
        revealed: false,
    };
    bsn! {
        #ProfileRow
        row
        ProfileTitle(#ProfileTitle)
        @directory_row_scene()
        Children [
            Node { column_gap: px(8) }
            Children [
                @directory_row_title_scene(#ProfileRow, #ProfileDetails)
                Children [
                    #ProfileTitle
                    @launcher_label_with_font(font.clone(), name, 18.0)
                    Pickable::IGNORE
                ]
                --
                @directory_row_action_scene()
                Node { min_width: px(88) }
                SelectProfile { row: #ProfileRow, label: #SelectCaption }
                on(toggle_profile_selection)
                Children [ #SelectCaption @caption("Select") Pickable::IGNORE ]
            ]
            --
            #ProfileDetails
            @directory_row_details_scene()
            Children [
                @{rename}
                ProfileRename(#ProfileRow)
                on(rename_profile)
                --
                @FeathersButton
                AccessibleLabel("Show or hide profile UUID")
                Node { min_height: px(36), height: Val::Auto }
                reveal
                UuidLabel(#UuidLabel)
                on(toggle_uuid)
                Children [
                    #UuidLabel
                    @launcher_label_with_font(font.clone(), HIDDEN_UUID, 14.0)
                    TextLayout { linebreak: LineBreak::AnyCharacter }
                    Pickable::IGNORE
                ]
                --
                @directory_detail_button_scene(font.clone(), "Delete", ButtonVariant::Normal)
                DeleteProfile(#ProfileRow)
                on(delete_profile)
            ]
        ]
    }
}

fn toggle_profile_selection(
    event: On<Activate>,
    buttons: Query<&SelectProfile>,
    rows: Query<(&ProfileRow, &InheritedVisibility)>,
    mut selected: ResMut<SelectedProfile>,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    let button = buttons.get(event.entity).expect("select profile button");
    let (row, visibility) = rows.get(button.row).expect("profile row");
    if !visibility.get() {
        return;
    }
    match ConfigDirectory::executable().toggle_profile_selection(row.id, selected.0) {
        Ok(selection) => {
            selected.0 = selection;
            feedback.clear(DirectoryKind::Profile);
        }
        Err(error) => feedback.report(DirectoryKind::Profile, error),
    }
}

fn delete_profile(
    event: On<Activate>,
    buttons: Query<&DeleteProfile>,
    rows: Query<&ProfileRow>,
    add: Single<Entity, With<AddProfile>>,
    mut selected: ResMut<SelectedProfile>,
    mut feedback: ResMut<DirectoryFeedback>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let row = buttons.get(event.entity).expect("delete profile button").0;
    let Ok(profile) = rows.get(row) else { return };
    if let Err(error) =
        ConfigDirectory::executable().remove_launcher_entry::<ProfileRecord>(profile.id)
    {
        return feedback.report(DirectoryKind::Profile, error);
    }
    if selected.0 == Some(profile.id) {
        selected.0 = None;
    }
    feedback.clear(DirectoryKind::Profile);
    focus.set(*add, FocusCause::Auto);
    commands.entity(row).try_despawn();
}

fn sync_selected_name(
    profile: SelectedProfileIdentity,
    mut label: Single<&mut Text, With<SelectedProfileName>>,
) {
    let name = profile.resolve().map_or(GUEST_NAME, |(_, name)| name);
    if label.0 != name {
        label.0 = name.to_owned();
    }
}

fn sync_profile_selection(
    selected: Res<SelectedProfile>,
    mut buttons: Query<(Ref<SelectProfile>, &mut ButtonVariant)>,
    rows: Query<&ProfileRow>,
    mut labels: Query<&mut Text>,
) {
    for (button, mut variant) in &mut buttons {
        if !selected.is_changed() && !button.is_added() {
            continue;
        }
        let row = rows.get(button.row).expect("profile row");
        let is_selected = selected.0 == Some(row.id);
        labels
            .get_mut(button.label)
            .expect("select profile caption")
            .0 = if is_selected { "Selected" } else { "Select" }.into();
        variant.set_if_neq(if is_selected {
            ButtonVariant::Normal
        } else {
            ButtonVariant::Primary
        });
    }
}

fn rename_profile(
    event: On<FocusLost>,
    editors: Query<&ProfileRename>,
    mut inputs: Query<&mut EditableText>,
    mut rows: Query<&mut ProfileRow>,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    let editor = editors.get(event.entity).expect("profile name editor");
    let mut input = inputs
        .get_mut(event.original_event_target())
        .expect("profile name input");
    let mut row = rows.get_mut(editor.0).expect("profile row");
    if let Some(record) = PROFILE_NAME.commit_rename(
        &mut input,
        row.id,
        &row.record.name,
        |record: &mut ProfileRecord| &mut record.name,
        &mut feedback,
        DirectoryKind::Profile,
    ) {
        row.record = record;
    }
}

fn toggle_uuid(
    event: On<Activate>,
    mut controls: Query<(&InheritedVisibility, &mut RevealUuid, &UuidLabel)>,
    mut labels: Query<&mut Text>,
) {
    let (visible, mut control, label) =
        controls.get_mut(event.entity).expect("profile UUID button");
    if visible.get() {
        let reveal = !control.revealed;
        set_uuid_visibility(&mut control, &mut labels, label.0, reveal);
    }
}

fn hide_closed_uuids(
    mut controls: Query<
        (&InheritedVisibility, &mut RevealUuid, &UuidLabel),
        Changed<InheritedVisibility>,
    >,
    mut labels: Query<&mut Text>,
) {
    for (visible, mut control, label) in &mut controls {
        if !visible.get() && control.revealed {
            set_uuid_visibility(&mut control, &mut labels, label.0, false);
        }
    }
}

fn set_uuid_visibility(
    control: &mut RevealUuid,
    labels: &mut Query<&mut Text>,
    label: Entity,
    reveal: bool,
) {
    control.revealed = reveal;
    labels.get_mut(label).expect("profile UUID label").0 = if reveal {
        format!("UUID: {}", control.id)
    } else {
        HIDDEN_UUID.to_owned()
    };
}

fn filter_profiles(
    filter: Single<(Entity, Ref<SearchQuery>), With<ProfileSearch>>,
    mut rows: Query<(
        Entity,
        Ref<ProfileRow>,
        &ProfileTitle,
        &mut Node,
        &mut Visibility,
    )>,
    mut labels: Query<&mut Text>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
) {
    let (filter_entity, filter) = filter.into_inner();
    for (entity, row, title, mut node, mut visibility) in &mut rows {
        if row.is_changed() {
            labels
                .get_mut(title.0)
                .expect("profile title")
                .0
                .clone_from(&row.record.name);
        } else if !filter.is_changed() {
            continue;
        }
        sync_directory_row_visibility(
            entity,
            &mut node,
            &mut visibility,
            filter.matches(&row.record.name),
            filter_entity,
            &parents,
            &mut focus,
        );
    }
}
