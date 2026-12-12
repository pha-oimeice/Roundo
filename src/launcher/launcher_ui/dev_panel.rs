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

use super::{
    LauncherFont, LauncherMenu, LocalScreen, back_from_launcher_panel,
    content_header_divider_scene,
    directory::{
        DirectoryFeedback, DirectoryIndicator, DirectoryKind, directory_row_action_scene,
        directory_row_details_scene, directory_row_scene, directory_row_title_scene,
        directory_scene, sync_directory_row_visibility,
    },
    form::{TextField, close_directory_form},
    highlight::set_button_enabled,
    launcher_directory_card_scene, launcher_label_with_font, launcher_tab_header_scene,
    launcher_tab_list_scene, launcher_tabbed_content_layout_scene, menu_emoji_scene, menu_icons,
    menu_panel_dock_scene,
    menu_rail::{self, RailSide},
    search::{SearchQuery, search_field_scene},
    show_node,
};
use crate::launcher::{
    structure_library::{StructureDraft, StructureLibrary, StructureName},
    structure_scene::StructureSession,
};

const EDGE_REVEAL_PX: f32 = 12.0;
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
                (sync_browser, filter_rows)
                    .chain()
                    .run_if(in_state(LocalScreen::Launcher)),
            );
    }
}

#[derive(Clone, Component, Default)]
struct DevPanel;

#[derive(Clone, Component, Default)]
struct StructurePage;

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
struct StructureEntry(StructureName);

#[derive(Component, FromTemplate)]
struct EditStructure(Entity);

#[derive(Resource, Default)]
struct Browser {
    library: Option<StructureLibrary>,
    files: Vec<StructureName>,
}

impl Browser {
    fn refresh(&mut self, feedback: &mut DirectoryFeedback) {
        match StructureLibrary::workspace().and_then(|library| Ok((library.list()?, library))) {
            Ok((files, library)) => {
                self.files = files;
                self.library = Some(library);
                feedback.clear(DIRECTORY);
            }
            Err(error) => {
                self.files.clear();
                self.library = None;
                feedback.report(DIRECTORY, error);
            }
        }
    }
}

pub(super) fn scene(font: Handle<Font>, emoji_font: Handle<Font>) -> impl Scene {
    let side = RailSide::Left;
    let page = page_scene(font.clone(), emoji_font.clone());
    bsn! {
        @menu_rail::overlay_scene(side)
        DevPanel
        Children [
            @menu_rail::rail_scene(side)
            ZIndex(1)
            Children [
                @menu_rail::button_scene(side, font, "World Structure Editor", menu_emoji_scene(emoji_font, menu_icons::STRUCTURE, 27.0))
                on(toggle_page)
            ]
            --
            @menu_panel_dock_scene()
            Node { justify_content: JustifyContent::FlexStart }
            Children [ @{page} ]
        ]
    }
}

fn page_scene(font: Handle<Font>, emoji: Handle<Font>) -> impl Scene {
    let local = directory_scene(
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
        search_field_scene(
            font.clone(),
            emoji,
            "Filter structures by name",
            bsn! { Filter },
        ),
    );
    let content = bsn! {
        @launcher_tabbed_content_layout_scene()
        Children [
            @launcher_tab_list_scene(#LocalTab)
            Children [
                #LocalTab
                @launcher_tab_header_scene(font, "Local", #LocalDirectory)
            ]
            --
            @content_header_divider_scene()
            --
            #LocalDirectory
            @{local}
        ]
    };
    bsn! { @launcher_directory_card_scene(content) StructurePage }
}

fn toggle_page(
    event: On<Activate>,
    screen: Res<State<LocalScreen>>,
    mut menu: ResMut<LauncherMenu>,
    rail: Single<&Node, With<DevPanel>>,
    mut browser: ResMut<Browser>,
    mut feedback: ResMut<DirectoryFeedback>,
    mut focus: ResMut<InputFocus>,
) {
    if *screen.get() != LocalScreen::Launcher || rail.display == Display::None {
        return;
    }
    match *menu {
        LauncherMenu::S0 => {
            browser.refresh(&mut feedback);
            *menu = LauncherMenu::DevStructures;
        }
        LauncherMenu::DevStructures => {
            *menu = LauncherMenu::S0;
            focus.set(event.entity, FocusCause::Auto);
        }
        _ => {}
    }
}

fn sync_panel(
    screen: Res<State<LocalScreen>>,
    menu: Res<LauncherMenu>,
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    panel: Single<(Entity, &mut Node, &mut Visibility), (With<DevPanel>, Without<StructurePage>)>,
    page: Single<(Entity, &mut Node, &mut Visibility), With<StructurePage>>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
) {
    let (panel, mut node, mut visibility) = panel.into_inner();
    let (page, mut page_node, mut page_visibility) = page.into_inner();
    let rail_was_open = node.display != Display::None;
    let page_was_open = page_node.display != Display::None;
    let in_launcher = *screen.get() == LocalScreen::Launcher;
    let page_open = in_launcher && *menu == LauncherMenu::DevStructures;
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
    let closing = if rail_was_open && !rail_open {
        Some(panel)
    } else if page_was_open && !page_open {
        Some(page)
    } else {
        None
    };
    if let (Some(closing), Some(focused)) = (closing, focus.get())
        && (focused == closing
            || parents
                .iter_ancestors(focused)
                .any(|parent| parent == closing))
    {
        focus.clear();
    }
    show_node(&mut page_node, &mut page_visibility, page_open);
    show_node(&mut node, &mut visibility, rail_open);
}

fn sync_browser(
    browser: Res<Browser>,
    list: Single<Entity, With<FileList>>,
    filter: Single<Entity, With<Filter>>,
    font: Res<LauncherFont>,
    parents: Query<&ChildOf>,
    mut previous: Local<Vec<StructureName>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if !browser.is_changed() || *previous == browser.files {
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
    for name in &browser.files {
        commands
            .spawn_scene(structure_row_scene(font.0.clone(), name.clone()))
            .insert(ChildOf(*list));
    }
    previous.clone_from(&browser.files);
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

fn structure_row_scene(font: Handle<Font>, name: StructureName) -> impl Scene {
    let title = name.as_ref().to_owned();
    let file_label = format!("File: {title}.toml");
    let entry = StructureEntry(name);
    bsn! {
        #StructureRow
        @directory_row_scene()
        entry
        Children [
            Node { column_gap: px(8) }
            Children [
                @directory_row_title_scene(#StructureRow, #Details)
                DirectoryIndicator(#ExpansionIndicator)
                Children [
                    @launcher_label_with_font(font.clone(), title, 18.0) Pickable::IGNORE
                    --
                    #ExpansionIndicator
                    @launcher_label_with_font(font.clone(), "+", 18.0) Pickable::IGNORE
                ]
                --
                @directory_row_action_scene()
                EditStructure(#StructureRow)
                on(edit_structure)
                Children [ @caption("Edit") Pickable::IGNORE ]
            ]
            --
            #Details
            @directory_row_details_scene()
            Children [ @launcher_label_with_font(font, file_label, 16.0) ]
        ]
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
    if *menu != LauncherMenu::DevStructures {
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
        draft: impl FnOnce(&StructureLibrary) -> Result<StructureDraft, String>,
    ) -> bool {
        if *self.screen.get() != LocalScreen::Launcher
            || *self.menu != LauncherMenu::DevStructures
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
            let draft = draft(&library)?;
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
        let name = &rows.get(action.0).expect("structure row").0;
        editor.request(|library| library.load(name.clone()));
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
    if editor.request(|library| {
        let (name, edge) =
            draft_fields(&name, &edge).ok_or("Enter a name and a positive integer edge length.")?;
        library.new_draft(StructureName::parse(&name)?, edge)
    }) {
        close_directory_form(&mut editor.commands, &mut focus, *form, *add);
    }
}
