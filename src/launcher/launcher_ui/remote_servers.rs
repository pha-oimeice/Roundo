use super::{
    LauncherFont, SIDEBAR,
    directory::{
        DirectoryDisclosure, DirectoryFeedback, DirectoryIndicator, DirectoryKind, directory_scene,
        sync_directory_row_visibility, toggle_directory_details,
    },
    form::TextField,
    highlight::set_button_enabled,
    launcher_label_with_font,
    search::{SearchQuery, search_field_scene},
};
use bevy::{
    ecs::template::FromTemplate,
    feathers::{
        controls::{ButtonVariant, FeathersButton, FeathersTextInput, FeathersTextInputContainer},
        display::caption,
        font_styles::InheritableFont,
    },
    input_focus::{AutoFocus, FocusCause, InputFocus},
    prelude::*,
    scene::Scene,
    text::{EditableText, TextEdit, TextEditChange},
    ui::InteractionDisabled,
    ui_widgets::Activate,
};
use roundo_infrastructure::user_config::{ConfigDirectory, LauncherEntryId, RemoteServerRecord};

const NEW_SERVER_NAME: TextField = TextField {
    label: "Name",
    required: true,
};
const NEW_SERVER_ADDRESS: TextField = TextField {
    label: "Address",
    required: true,
};

pub(super) struct RemoteDirectoryPlugin;

impl Plugin for RemoteDirectoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync_remote_rows);
    }
}

#[derive(Clone, Component, Default)]
struct RemoteList;

#[derive(Clone, Component, Default)]
struct RemoteFilter;

#[derive(Clone, Component, Default)]
struct AddServer;

#[derive(Clone, Component, Default)]
struct FormSlot;

#[derive(Clone, Component, Default)]
struct AddForm;

#[derive(Clone, Component, Default)]
struct NewName;

#[derive(Clone, Component, Default)]
struct NewAddress;

#[derive(Clone, Component, Default)]
struct Submit;

#[derive(Clone, Component)]
struct RemoteEntry {
    id: LauncherEntryId,
    record: RemoteServerRecord,
}

#[derive(Component, FromTemplate)]
struct RemoteRow {
    title: Entity,
    name: Entity,
    address: Entity,
    save: Entity,
}

#[derive(Component, FromTemplate)]
struct RemoteRowAction(Entity);

pub(super) fn remote_server_list_scene(font: Handle<Font>, emoji: Handle<Font>) -> impl Scene {
    let rows = ConfigDirectory::executable()
        .load_launcher_entries::<RemoteServerRecord>()
        .unwrap_or_else(|error| panic!("{error}"))
        .into_iter()
        .map(|(id, record)| row_scene(font.clone(), RemoteEntry { id, record }))
        .collect::<Vec<_>>();
    directory_scene(
        DirectoryKind::Remote,
        font.clone(),
        bsn! { RemoteList Children [ {rows} ] },
        bsn! {
            AddServer
            @FeathersButton { @caption: bsn! { @caption("+") } }
            AccessibleLabel("Add a remote server")
            on(toggle_add_form)
        },
        bsn! { FormSlot },
        search_field_scene(
            font,
            emoji,
            "Filter remote servers by name or address",
            bsn! { RemoteFilter },
        ),
    )
}

fn toggle_add_form(
    _: On<Activate>,
    form: Query<Entity, With<AddForm>>,
    slot: Single<Entity, With<FormSlot>>,
    add: Single<Entity, With<AddServer>>,
    font: Res<LauncherFont>,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
) {
    if let Ok(form) = form.single() {
        close_form(&mut commands, &mut focus, form, *add);
    } else {
        commands
            .spawn_scene(add_form_scene(font.0.clone()))
            .insert(ChildOf(*slot));
    }
}

fn server_field(font: Handle<Font>, label: impl Into<String>) -> impl Scene {
    bsn! {
        Node { align_items: AlignItems::Center, column_gap: px(8) }
        Children [ @launcher_label_with_font(font, label, 16.0) ]
    }
}

fn server_input_container(font: Handle<Font>) -> impl Scene {
    bsn! {
        @FeathersTextInputContainer
        InheritableFont { font: font, font_size: FontSize::Px(16.0) }
        Node { min_width: px(0) }
    }
}

fn add_form_scene(font: Handle<Font>) -> impl Scene {
    let initially_disabled = NEW_SERVER_NAME.required || NEW_SERVER_ADDRESS.required;
    bsn! {
        AddForm
        Node { flex_direction: FlexDirection::Column, row_gap: px(8), padding: {UiRect::all(px(12))} }
        BackgroundColor(SIDEBAR)
        Children [
            @launcher_label_with_font(font.clone(), "Add a remote server", 18.0)
            --
            @server_field(font.clone(), NEW_SERVER_NAME.display_label())
            Children [
                @server_input_container(font.clone())
                Children [
                    @FeathersTextInput
                    Node { min_width: px(0) }
                    AccessibleLabel("Server name")
                    NewName
                    AutoFocus
                    on(sync_submit)
                ]
            ]
            --
            @server_field(font.clone(), NEW_SERVER_ADDRESS.display_label())
            Children [
                @server_input_container(font.clone())
                Children [
                    @FeathersTextInput
                    Node { min_width: px(0) }
                    AccessibleLabel("Server address")
                    NewAddress
                    on(sync_submit)
                ]
            ]
            --
            Node { justify_content: JustifyContent::FlexEnd, column_gap: px(8) }
            Children [
                @FeathersButton { @caption: bsn! { @caption("Cancel") } }
                InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                on(cancel_add)
                --
                @FeathersButton { @caption: bsn! { @caption("Add") }, @variant: ButtonVariant::Primary }
                InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                Submit
                @{initially_disabled.then(|| bsn! { InteractionDisabled })}
                on(add_row)
            ]
        ]
    }
}

fn form_values(name: &EditableText, address: &EditableText) -> Option<RemoteServerRecord> {
    Some(RemoteServerRecord {
        name: NEW_SERVER_NAME.read(name)?,
        address: NEW_SERVER_ADDRESS.read(address)?,
    })
}

fn sync_submit(
    _: On<TextEditChange>,
    name: Single<&EditableText, With<NewName>>,
    address: Single<&EditableText, With<NewAddress>>,
    button: Single<(Entity, Has<InteractionDisabled>), With<Submit>>,
    mut commands: Commands,
) {
    let (button, disabled) = *button;
    set_button_enabled(
        &mut commands,
        button,
        disabled,
        form_values(&name, &address).is_some(),
    );
}

fn cancel_add(
    _: On<Activate>,
    form: Single<Entity, With<AddForm>>,
    add: Single<Entity, With<AddServer>>,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
) {
    close_form(&mut commands, &mut focus, *form, *add);
}

fn close_form(commands: &mut Commands, focus: &mut InputFocus, form: Entity, add: Entity) {
    focus.set(add, FocusCause::Auto);
    commands.entity(form).try_despawn();
}

fn add_row(
    _: On<Activate>,
    name: Single<&EditableText, With<NewName>>,
    address: Single<&EditableText, With<NewAddress>>,
    form: Single<Entity, With<AddForm>>,
    list: Single<Entity, With<RemoteList>>,
    add: Single<Entity, With<AddServer>>,
    font: Res<LauncherFont>,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    let Some(record) = form_values(&name, &address) else {
        return;
    };
    let id = match ConfigDirectory::executable().create_launcher_entry(record.clone()) {
        Ok(id) => id,
        Err(error) => return feedback.report(DirectoryKind::Remote, error),
    };
    feedback.clear(DirectoryKind::Remote);
    commands
        .spawn_scene(row_scene(font.0.clone(), RemoteEntry { id, record }))
        .insert(ChildOf(*list));
    close_form(&mut commands, &mut focus, *form, *add);
}

fn row_scene(font: Handle<Font>, entry: RemoteEntry) -> impl Scene {
    let name = entry.record.name.clone();
    let name_edit = TextEdit::Insert(name.clone().into());
    let address_edit = TextEdit::Insert(entry.record.address.clone().into());
    bsn! {
        #RemoteRow
        entry
        RemoteRow { title: #ServerTitle, name: #ServerName, address: #ServerAddress, save: #SaveRemote }
        Node { flex_direction: FlexDirection::Column, flex_shrink: 0.0 }
        Children [
            @FeathersButton
            Node { width: percent(100), min_height: px(36), justify_content: JustifyContent::SpaceBetween, column_gap: px(12), overflow: {Overflow::clip()} }
            DirectoryDisclosure { row: #RemoteRow, body: #RemoteDetails }
            DirectoryIndicator(#ExpansionIndicator)
            on(toggle_directory_details)
            Children [
                #ServerTitle
                @launcher_label_with_font(font.clone(), name, 18.0)
                Pickable::IGNORE
                --
                #ExpansionIndicator
                @launcher_label_with_font(font.clone(), "+", 18.0)
                Pickable::IGNORE
            ]
            --
            #RemoteDetails
            Visibility::Hidden
            Node { display: Display::None, flex_direction: FlexDirection::Column, row_gap: px(8), padding: {UiRect::all(px(12))} }
            BackgroundColor(SIDEBAR)
            Children [
                @server_field(font.clone(), "Name:")
                Children [
                    @server_input_container(font.clone())
                    Children [
                        #ServerName
                        @FeathersTextInput
                        Node { min_width: px(0) }
                        AccessibleLabel("Server name")
                        EditableText { pending_edits: {vec![name_edit]} }
                    ]
                ]
                --
                @server_field(font.clone(), "Address:")
                Children [
                    @server_input_container(font.clone())
                    Children [
                        #ServerAddress
                        @FeathersTextInput
                        Node { min_width: px(0) }
                        AccessibleLabel("Server address")
                        EditableText { pending_edits: {vec![address_edit]} }
                    ]
                ]
                --
                Node { justify_content: JustifyContent::FlexEnd, column_gap: px(8) }
                Children [
                    @FeathersButton { @caption: bsn! { @caption("Remove") } }
                    InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                    RemoteRowAction(#RemoteRow)
                    on(remove_row)
                    --
                    #SaveRemote
                    @FeathersButton { @caption: bsn! { @caption("Save") }, @variant: ButtonVariant::Primary }
                    InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                    InteractionDisabled
                    RemoteRowAction(#RemoteRow)
                    on(save_row)
                ]
            ]
        ]
    }
}

fn sync_remote_rows(
    filter: Single<(Entity, Ref<SearchQuery>), With<RemoteFilter>>,
    inputs: Query<Ref<EditableText>>,
    mut rows: Query<(
        Entity,
        &RemoteRow,
        Ref<RemoteEntry>,
        &mut Node,
        &mut Visibility,
    )>,
    mut labels: Query<&mut Text>,
    parents: Query<&ChildOf>,
    buttons: Query<Has<InteractionDisabled>, With<RemoteRowAction>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let (filter_entity, filter) = filter.into_inner();
    for (entity, row, entry, mut node, mut visibility) in &mut rows {
        let name = inputs.get(row.name).expect("remote name field");
        let address = inputs.get(row.address).expect("remote address field");
        if entry.is_changed() || name.is_changed() || address.is_changed() {
            let enabled = form_values(&name, &address).is_some_and(|draft| draft != entry.record);
            let disabled = buttons.get(row.save).expect("remote save button");
            set_button_enabled(&mut commands, row.save, disabled, enabled);
        }
        if entry.is_changed() {
            labels
                .get_mut(row.title)
                .expect("remote row title")
                .0
                .clone_from(&entry.record.name);
        } else if !filter.is_changed() {
            continue;
        }
        let matches = filter.matches(&entry.record.name) || filter.matches(&entry.record.address);
        sync_directory_row_visibility(
            entity,
            &mut node,
            &mut visibility,
            matches,
            filter_entity,
            &parents,
            &mut focus,
        );
    }
}

fn save_row(
    event: On<Activate>,
    buttons: Query<&RemoteRowAction>,
    mut rows: Query<(&RemoteRow, &mut RemoteEntry)>,
    inputs: Query<&EditableText>,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    let action = buttons.get(event.entity).expect("remote save button");
    let (row, mut entry) = rows.get_mut(action.0).expect("remote row");
    let name = inputs.get(row.name).expect("remote name field");
    let address = inputs.get(row.address).expect("remote address field");
    let Some(draft) = form_values(name, address).filter(|draft| draft != &entry.record) else {
        return;
    };
    match ConfigDirectory::executable().update_launcher_entry(
        entry.id,
        |record: &mut RemoteServerRecord| {
            if *record != entry.record {
                return Err(
                    "server entry changed on disk; reopen the launcher before saving".into(),
                );
            }
            *record = draft;
            Ok(())
        },
    ) {
        Ok(record) => {
            entry.record = record;
            feedback.clear(DirectoryKind::Remote);
        }
        Err(error) => feedback.report(DirectoryKind::Remote, error),
    }
}

fn remove_row(
    event: On<Activate>,
    buttons: Query<&RemoteRowAction>,
    rows: Query<&RemoteEntry>,
    add: Single<Entity, With<AddServer>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
    mut feedback: ResMut<DirectoryFeedback>,
) {
    let row = buttons
        .get(event.entity)
        .expect("remove remote row button")
        .0;
    let entry = rows.get(row).expect("remote row");
    if let Err(error) =
        ConfigDirectory::executable().remove_launcher_entry::<RemoteServerRecord>(entry.id)
    {
        return feedback.report(DirectoryKind::Remote, error);
    }
    feedback.clear(DirectoryKind::Remote);
    focus.set(*add, FocusCause::Auto);
    commands.entity(row).try_despawn();
}
