use bevy::{
    ecs::{system::SystemParam, template::FromTemplate},
    feathers::{
        controls::{FeathersButton, FeathersTextInput, FeathersTextInputContainer},
        display::caption,
        font_styles::InheritableFont,
    },
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    scene::Scene,
    text::{EditableText, TextEditChange},
    ui::{InteractionDisabled, UiScale},
    ui_widgets::Activate,
    window::PrimaryWindow,
};
use roundo_local_coordinate::AtomicVoxelRegistry;
use std::collections::BTreeMap;

use super::{
    LauncherFont, LauncherMenu, LocalScreen, attribute_editor, back_from_launcher_panel,
    directory::{
        DirectoryFeedback, DirectoryKind, directory_row_action_scene, directory_row_details_scene,
        directory_row_scene, directory_row_title_scene, directory_scene,
        sync_directory_row_visibility,
    },
    floating_menu_panel_scene,
    form::{TextField, close_directory_form},
    highlight::set_button_enabled,
    launcher_directory_card_scene, launcher_label_with_font, list_button, list_label,
    menu_emoji_scene, menu_icons, menu_panel_dock_scene,
    menu_rail::{self, RailSide},
    search::{SearchQuery, search_field_scene},
    show_node, voxel_manager,
};
use crate::launcher::{
    structure_library::{StructureDraft, StructureLibrary, StructureName, StructureProfiles},
    structure_scene::StructureSession,
};

const EDGE_REVEAL_PX: f32 = 12.0;
const RIGHT_GAP_PERCENT: f32 = 65.0;
const NAME: TextField = TextField {
    label: "Name",
    required: true,
};
const EDGE: TextField = TextField {
    label: "Cube edge length",
    required: true,
};
const DIRECTORY: DirectoryKind = DirectoryKind::Structures;

pub(super) struct DevPanelPlugin;

impl Plugin for DevPanelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Browser>()
            .add_systems(Update, sync_panel.after(back_from_launcher_panel))
            .add_systems(
                Update,
                (
                    sync_browser,
                    filter_rows,
                    sync_profile_controls,
                    voxel_manager::sync,
                )
                    .chain()
                    .run_if(in_state(LocalScreen::Launcher)),
            );
    }
}

#[derive(Clone, Component, Default)]
struct DevPanel;

#[derive(Clone, Copy, Component, Eq, PartialEq)]
pub(super) enum DevPage {
    Structures,
    Voxels,
    Attributes,
}

#[derive(Clone, Copy, Component)]
struct OpenPage(DevPage);

#[derive(Clone, Component, Default)]
struct FileList;

#[derive(Clone, Component, Default)]
struct Filter;

#[derive(Clone, Component, Default)]
struct AddButton;

#[derive(Clone, Component, Default)]
struct FormSlot;

#[derive(Clone, Component, Default)]
struct CreateForm;

#[derive(Clone, Component, Default)]
struct NameInput;

#[derive(Clone, Component, Default)]
struct EdgeInput;

#[derive(Clone, Component, Default)]
struct CreateButton;

#[derive(Clone, Component)]
struct StructureEntry(StructureName, StructureProfiles);

#[derive(Component, FromTemplate)]
struct ProfileSlot(Entity);

#[derive(Clone, Component)]
struct ProfileAction {
    row: Entity,
    profile: Option<String>,
}

#[derive(Clone, Component)]
struct ProfileName(Entity);

#[derive(Component, FromTemplate)]
struct EditStructure(Entity);

#[derive(Resource, Default)]
struct Browser {
    library: Option<StructureLibrary>,
    files: Option<BTreeMap<StructureName, StructureProfiles>>,
}

impl Browser {
    fn refresh(&mut self, feedback: &mut DirectoryFeedback) {
        match StructureLibrary::workspace().and_then(|library| Ok((library.list()?, library))) {
            Ok((files, library)) => {
                self.files = Some(files);
                self.library = Some(library);
                feedback.clear(DIRECTORY);
            }
            Err(error) => {
                self.files = Some(BTreeMap::new());
                self.library = None;
                feedback.report(DIRECTORY, error);
            }
        }
    }
}

pub(super) fn scene(
    font: Handle<Font>,
    emoji_font: Handle<Font>,
    registry: &AtomicVoxelRegistry,
) -> impl Scene + use<> {
    let side = RailSide::Left;
    let page = page_scene(font.clone(), emoji_font.clone());
    let voxels = voxel_manager::scene(font.clone(), registry);
    let structures_page = DevPage::Structures;
    let voxels_page = DevPage::Voxels;
    let structures_button = OpenPage(structures_page);
    let voxels_button = OpenPage(voxels_page);
    let attributes = attribute_editor::scene(font.clone(), emoji_font.clone());
    let graph = attribute_editor::graph_view::scene(font.clone());
    let attributes_page = DevPage::Attributes;
    let attributes_button = OpenPage(attributes_page);
    bsn! {
        @menu_rail::overlay_scene(side)
        DevPanel
        Children [
            @menu_rail::rail_scene(side)
            ZIndex(1)
            Children [
                @menu_rail::button_scene(side, font.clone(), "World Structure Editor", menu_emoji_scene(emoji_font.clone(), menu_icons::STRUCTURE, 27.0))
                structures_button
                on(toggle_page)
                --
                @menu_rail::button_scene(side, font.clone(), "Voxel Manager", menu_emoji_scene(emoji_font.clone(), menu_icons::SPACE, 27.0))
                voxels_button
                on(toggle_page)
                --
                @menu_rail::button_scene(side, font, "Attribute Editor", menu_emoji_scene(emoji_font, menu_icons::ATTRIBUTES, 27.0))
                attributes_button
                on(toggle_page)
            ]
            --
            @menu_panel_dock_scene()
            Node { justify_content: JustifyContent::FlexStart }
            Children [
                @launcher_directory_card_scene(RIGHT_GAP_PERCENT, page)
                structures_page
                --
                @launcher_directory_card_scene(RIGHT_GAP_PERCENT, voxels)
                voxels_page
                --
                attributes_page
                Visibility::Hidden
                Node { display: Display::None, width: percent(100), min_width: px(0), min_height: px(0), column_gap: px(12) }
                Children [
                    @floating_menu_panel_scene(RIGHT_GAP_PERCENT)
                    Children [ @{attributes} ]
                    --
                    @{graph}
                ]
            ]
        ]
    }
}

fn page_scene(font: Handle<Font>, emoji: Handle<Font>) -> impl Scene {
    directory_scene(
        DIRECTORY,
        font.clone(),
        bsn! { FileList },
        bsn! {
            AddButton
            @FeathersButton { @caption: bsn! { @caption("+") } }
            AccessibleLabel("Create a structure")
            on(toggle_form)
        },
        bsn! { FormSlot },
        search_field_scene(font, emoji, "Filter structures by name", bsn! { Filter }),
    )
}

fn toggle_page(
    event: On<Activate>,
    screen: Res<State<LocalScreen>>,
    mut menu: ResMut<LauncherMenu>,
    rail: Single<&Node, With<DevPanel>>,
    buttons: Query<&OpenPage>,
    mut browser: ResMut<Browser>,
    mut feedback: ResMut<DirectoryFeedback>,
    mut focus: ResMut<InputFocus>,
) {
    if *screen.get() != LocalScreen::Launcher || rail.display == Display::None {
        return;
    }
    let target = buttons.get(event.entity).expect("dev page opener").0;
    match *menu {
        LauncherMenu::Dev(current) if current == target => {
            *menu = LauncherMenu::S0;
            focus.set(event.entity, FocusCause::Auto);
        }
        LauncherMenu::S0 | LauncherMenu::Dev(_) => {
            if target == DevPage::Structures {
                browser.refresh(&mut feedback);
            }
            *menu = LauncherMenu::Dev(target);
        }
        _ => {}
    }
}

fn sync_panel(
    screen: Res<State<LocalScreen>>,
    menu: Res<LauncherMenu>,
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    panel: Single<(Entity, &mut Node, &mut Visibility), (With<DevPanel>, Without<DevPage>)>,
    mut pages: Query<(Entity, &DevPage, &mut Node, &mut Visibility)>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
) {
    let (panel, mut node, mut visibility) = panel.into_inner();
    let rail_was_open = node.display != Display::None;
    let in_launcher = *screen.get() == LocalScreen::Launcher;
    let page_open = in_launcher && matches!(*menu, LauncherMenu::Dev(_));
    let rail_limit = if rail_was_open {
        menu_rail::WIDTH_PX
    } else {
        EDGE_REVEAL_PX
    } * ui_scale.0;
    let rail_hovered = window.focused
        && window
            .cursor_position()
            .is_some_and(|cursor| cursor.x < rail_limit);
    let rail_open = page_open || (in_launcher && *menu == LauncherMenu::S0 && rail_hovered);
    let mut closing = (rail_was_open && !rail_open).then_some(panel);
    for (entity, &page, mut page_node, mut page_visibility) in &mut pages {
        let visible = in_launcher && *menu == LauncherMenu::Dev(page);
        if closing.is_none() && !visible && page_node.display != Display::None {
            closing = Some(entity);
        }
        show_node(&mut page_node, &mut page_visibility, visible);
    }
    if let (Some(closing), Some(focused)) = (closing, focus.get())
        && (focused == closing
            || parents
                .iter_ancestors(focused)
                .any(|parent| parent == closing))
    {
        focus.clear();
    }
    show_node(&mut node, &mut visibility, rail_open);
}

fn sync_browser(
    mut browser: ResMut<Browser>,
    list: Single<Entity, With<FileList>>,
    filter: Single<Entity, With<Filter>>,
    font: Res<LauncherFont>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if browser.files.is_none() {
        return;
    }
    if focus.get().is_some_and(|entity| {
        parents
            .iter_ancestors(entity)
            .any(|ancestor| ancestor == *list)
    }) {
        focus.set(*filter, FocusCause::Auto);
    }
    commands.entity(*list).despawn_children();
    for (name, profiles) in browser.files.take().expect("pending structure list") {
        commands
            .spawn_scene(structure_row_scene(font.0.clone(), name, profiles))
            .insert(ChildOf(*list));
    }
}

fn filter_rows(
    filter: Single<(Entity, Ref<SearchQuery>), With<Filter>>,
    mut rows: Query<(Entity, Ref<StructureEntry>, &mut Node, &mut Visibility)>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
) {
    let (input, filter) = filter.into_inner();
    for (row, entry, mut node, mut visibility) in &mut rows {
        if filter.is_changed() || entry.is_added() {
            sync_directory_row_visibility(
                row,
                &mut node,
                &mut visibility,
                filter.matches(entry.0.as_ref()),
                input,
                &parents,
                &mut focus,
            );
        }
    }
}

fn structure_row_scene(
    font: Handle<Font>,
    name: StructureName,
    profiles: StructureProfiles,
) -> impl Scene {
    let title = name.as_ref().to_owned();
    let entry = StructureEntry(name, profiles);
    bsn! {
        #StructureRow
        @directory_row_scene()
        entry
        ProfileSlot(#Slot)
        Children [
            @directory_row_title_scene(#StructureRow, #Details)
            Children [ @launcher_label_with_font(font, title, 18.0) Pickable::IGNORE ]
            --
            #Details
            @directory_row_details_scene()
            Children [
                #Slot
                Node { flex_direction: FlexDirection::Column }
                --
                @directory_row_action_scene()
                EditStructure(#StructureRow)
                on(edit_structure)
                Children [ @caption("Edit") Pickable::IGNORE ]
            ]
        ]
    }
}

fn sync_profile_controls(
    rows: Query<(Entity, &StructureEntry, &ProfileSlot), Changed<StructureEntry>>,
    registry: Res<AtomicVoxelRegistry>,
    font: Res<LauncherFont>,
    mut commands: Commands,
) {
    for (row, entry, slot) in &rows {
        let font = font.0.clone();
        let (current, names) = entry.1.names();
        let description = format!(
            "Profile: {current}\n{}",
            entry.1.active().details(&registry)
        );
        let buttons = names.map(|name| {
            let action = ProfileAction { row, profile: Some(name.to_owned()) };
            let title = name.to_owned();
            let highlight = super::highlight::Highlight { selected: name == current, ..default() };
            bsn! {
                @list_button(title.clone())
                action
                highlight
                Node { min_height: px(32), padding: {UiRect::horizontal(px(8))}, max_width: percent(100), overflow: {Overflow::clip()} }
                on(change_profile)
                Children [ @list_label(font.clone(), title, 15.0) ]
            }
        }).collect::<Vec<_>>();
        let create = ProfileAction { row, profile: None };
        let field = ProfileName(row);
        commands.entity(slot.0).despawn_children();
        commands
            .spawn_scene(bsn! {
                Node { flex_direction: FlexDirection::Column, row_gap: px(8) }
                Children [
                    @launcher_label_with_font(font.clone(), description, 15.0)
                    TextLayout { linebreak: LineBreak::AnyCharacter }
                    --
                    Node { flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(6) }
                    Children [ {buttons} ]
                    --
                    Node { align_items: AlignItems::Center, column_gap: px(6) }
                    Children [
                        @FeathersTextInputContainer
                        InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                        Node { min_width: px(0), flex_grow: 1.0 }
                        Children [
                            @FeathersTextInput
                            field
                            AccessibleLabel("New structure profile name")
                            Node { min_width: px(0) }
                        ]
                        --
                        @list_button("New profile")
                        create
                        Node { min_height: px(32), padding: {UiRect::horizontal(px(8))} }
                        on(change_profile)
                        Children [ @list_label(font, "New profile", 15.0) ]
                    ]
                ]
            })
            .insert(ChildOf(slot.0));
    }
}

fn change_profile(
    event: On<Activate>,
    menu: Res<LauncherMenu>,
    screen: Res<State<LocalScreen>>,
    buttons: Query<(&ProfileAction, &InheritedVisibility)>,
    inputs: Query<(&ProfileName, &EditableText)>,
    mut rows: Query<&mut StructureEntry>,
    edits: Query<(Entity, &EditStructure)>,
    registry: Res<AtomicVoxelRegistry>,
    mut feedback: ResMut<DirectoryFeedback>,
    mut focus: ResMut<InputFocus>,
) {
    let (action, visible) = buttons.get(event.entity).expect("structure profile button");
    if *menu != LauncherMenu::Dev(DevPage::Structures)
        || *screen.get() != LocalScreen::Launcher
        || !visible.get()
    {
        return;
    }
    let mut row = rows.get_mut(action.row).expect("structure row");
    let profiles = &mut row.bypass_change_detection().1;
    let result = (|| {
        if let Some(profile) = &action.profile {
            profiles.candidate(profile)?.decode(&registry)?;
            profiles.select(profile)
        } else {
            let (_, field) = inputs
                .iter()
                .find(|(input, _)| input.0 == action.row)
                .expect("profile name");
            profiles.active().decode(&registry)?;
            profiles.create(&field.value().to_string())
        }
    })();
    match result {
        Ok(()) => {
            row.set_changed();
            feedback.clear(DIRECTORY);
            let (edit, _) = edits
                .iter()
                .find(|(_, edit)| edit.0 == action.row)
                .expect("structure edit");
            focus.set(edit, FocusCause::Auto);
        }
        Err(error) => feedback.report(DIRECTORY, error),
    }
}

fn toggle_form(
    _: On<Activate>,
    menu: Res<LauncherMenu>,
    slot: Single<Entity, With<FormSlot>>,
    form: Option<Single<Entity, With<CreateForm>>>,
    add: Single<Entity, With<AddButton>>,
    font: Res<LauncherFont>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if *menu != LauncherMenu::Dev(DevPage::Structures) {
        return;
    }
    if let Some(form) = form {
        close_directory_form(&mut commands, &mut focus, *form, *add);
    } else {
        commands
            .spawn_scene(create_form_scene(font.0.clone()))
            .insert(ChildOf(*slot));
    }
}

fn create_form_scene(font: Handle<Font>) -> impl Scene {
    let edge_label = EDGE.display_label();
    let form = NAME.create_scene(
        font.clone(),
        "Create a structure",
        bsn! { NameInput AccessibleLabel("Structure name") on(sync_create_button) },
        bsn_list! {
            Node { align_items: AlignItems::Center, column_gap: px(12) }
            Children [
                @launcher_label_with_font(font.clone(), edge_label, 16.0)
                --
                @FeathersTextInputContainer
                Node { min_width: px(0) }
                InheritableFont { font, font_size: FontSize::Px(16.0) }
                Children [
                    @FeathersTextInput
                    EdgeInput
                    Node { min_width: px(0) }
                    AccessibleLabel("Cube edge length")
                    on(sync_create_button)
                ]
            ]
        },
        bsn! { on(cancel_form) },
        bsn! { CreateButton on(create_structure) },
    );
    bsn! { @{form} CreateForm }
}

fn draft_fields(name: &EditableText, edge: &EditableText) -> Option<(String, i64)> {
    Some((
        NAME.read(name)?,
        EDGE.read(edge)?
            .parse::<i64>()
            .ok()
            .filter(|&value| value > 0)?,
    ))
}

fn sync_create_button(
    _: On<TextEditChange>,
    name: Single<&EditableText, With<NameInput>>,
    edge: Single<&EditableText, With<EdgeInput>>,
    button: Single<(Entity, Has<InteractionDisabled>), With<CreateButton>>,
    mut commands: Commands,
) {
    let (button, disabled) = *button;
    set_button_enabled(
        &mut commands,
        button,
        disabled,
        draft_fields(&name, &edge).is_some(),
    );
}

fn cancel_form(
    _: On<Activate>,
    form: Single<Entity, With<CreateForm>>,
    add: Single<Entity, With<AddButton>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    close_directory_form(&mut commands, &mut focus, *form, *add);
}

#[derive(SystemParam)]
struct EditorEntry<'w, 's> {
    screen: Res<'w, State<LocalScreen>>,
    menu: Res<'w, LauncherMenu>,
    browser: Res<'w, Browser>,
    next: ResMut<'w, NextState<LocalScreen>>,
    registry: Res<'w, AtomicVoxelRegistry>,
    feedback: ResMut<'w, DirectoryFeedback>,
    commands: Commands<'w, 's>,
}

impl EditorEntry<'_, '_> {
    fn request(
        &mut self,
        draft: impl FnOnce(&StructureLibrary, &AtomicVoxelRegistry) -> Result<StructureDraft, String>,
    ) -> bool {
        if *self.screen.get() != LocalScreen::Launcher
            || *self.menu != LauncherMenu::Dev(DevPage::Structures)
            || !matches!(*self.next, NextState::Unchanged)
        {
            return false;
        }
        let prepared = (|| {
            let library = self
                .browser
                .library
                .clone()
                .ok_or("The source workspace is unavailable")?;
            let draft = draft(&library, &self.registry)?;
            StructureSession::prepare(library, draft, &self.registry)
        })();
        match prepared {
            Ok(session) => {
                self.feedback.clear(DIRECTORY);
                self.commands.insert_resource(session);
                self.next.set(LocalScreen::Editor);
                true
            }
            Err(error) => {
                self.feedback.report(DIRECTORY, error);
                false
            }
        }
    }
}

fn edit_structure(
    event: On<Activate>,
    buttons: Query<(&EditStructure, &InheritedVisibility)>,
    rows: Query<&StructureEntry>,
    mut editor: EditorEntry,
) {
    let (action, visible) = buttons.get(event.entity).expect("structure edit button");
    if visible.get() {
        let profiles = &rows.get(action.0).expect("structure row").1;
        editor.request(|_, registry| StructureDraft::open(profiles, registry));
    }
}

fn create_structure(
    _: On<Activate>,
    name: Single<&EditableText, With<NameInput>>,
    edge: Single<&EditableText, With<EdgeInput>>,
    form: Single<Entity, With<CreateForm>>,
    add: Single<Entity, With<AddButton>>,
    mut focus: ResMut<InputFocus>,
    mut editor: EditorEntry,
) {
    if editor.request(|library, registry| {
        let (name, edge) =
            draft_fields(&name, &edge).ok_or("Enter a name and a positive integer edge length.")?;
        library.new_draft(StructureName::parse(&name)?, edge, registry)
    }) {
        close_directory_form(&mut editor.commands, &mut focus, *form, *add);
    }
}
