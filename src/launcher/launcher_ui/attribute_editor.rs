//! Definition editor. A page switch keeps the draft; only Save writes it.

use super::{
    LauncherFont, LauncherMenu, LocalScreen,
    dev_panel::DevPage,
    directory::sync_directory_row_visibility,
    highlight::Highlight,
    launcher_label_with_font, launcher_scroll_area_scene, list_button, list_label,
    search::{SearchQuery, search_field_scene},
};
use crate::launcher::attribute_library::AttributeLibrary;
use bevy::{
    feathers::{
        controls::{FeathersTextInput, FeathersTextInputContainer},
        font_styles::InheritableFont,
    },
    input_focus::InputFocus,
    prelude::*,
    scene::Scene,
    text::{EditableText, TextEdit},
    ui_widgets::Activate,
};
use roundo_infrastructure::user_config::{LauncherEntryId, LocalSaveRecord, SaveDirectory};

pub(super) mod graph_view;

pub(super) struct AttributeEditorPlugin;

impl Plugin for AttributeEditorPlugin {
    fn build(&self, app: &mut App) {
        let library = AttributeLibrary::load()
            .unwrap_or_else(|e| panic!("Cannot load attribute profiles: {e}"));
        app.insert_resource(library)
            .init_resource::<View>()
            .init_resource::<graph_view::DisplayCache>()
            .init_resource::<graph_view::PointerState>()
            .init_resource::<graph_view::Placements>()
            .add_observer(apply_action)
            .add_systems(
                Update,
                (
                    graph_view::route_pointer,
                    rebuild,
                    filter_rows,
                    graph_view::sync,
                    graph_view::sync_edge_menu,
                )
                    .chain()
                    .run_if(in_state(LocalScreen::Launcher)),
            );
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Page {
    #[default]
    Node,
    Analysis,
    Profiles,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    #[default]
    View,
    Edit,
}

type Name = &'static str;
type Edge = (Name, Name);

#[derive(Clone, Copy, Default, PartialEq)]
struct Endpoints {
    start: Option<Name>,
    end: Option<Name>,
}

#[derive(Default, Resource)]
struct View {
    mode: Mode,
    page: Page,
    endpoints: Endpoints,
    inspected: Option<Name>,
}

#[derive(Clone, Component, Event)]
enum Action {
    Page(Page),
    Select(Option<Name>, Option<graph_view::Click>),
    Mode(Mode),
    ReverseEdge,
    DeleteEdge,
    Profile(String),
    Create,
    EditSave(LauncherEntryId, bool),
    Save,
    Discard,
}

#[derive(Clone, Copy, Component, PartialEq)]
enum Field {
    Maximum(Name),
    Default(Name),
    ProfileName,
}

#[derive(Clone, Component, Default)]
struct Body;
#[derive(Clone, Component, Default)]
struct Title;
#[derive(Clone, Component, Default)]
struct Notice;
#[derive(Clone, Component, Default)]
struct Filter;
#[derive(Clone, Component, Default)]
struct FilterBar;
#[derive(Clone, Component)]
struct Searchable(String);

pub(super) fn scene(font: Handle<Font>, emoji: Handle<Font>) -> impl Scene {
    let pages = [
        (Page::Node, "Node"),
        (Page::Analysis, "Analysis"),
        (Page::Profiles, "Profiles"),
    ]
    .into_iter()
    .map(|(page, label)| button(font.clone(), label, Action::Page(page)))
    .collect::<Vec<_>>();
    let content = launcher_scroll_area_scene(bsn_list! {
        Body
        Node { flex_direction: FlexDirection::Column, flex_shrink: 0.0, row_gap: px(8) }
    });
    bsn! {
        Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, min_height: px(0), row_gap: px(8) }
        Children [
            @launcher_label_with_font(font.clone(), "Attribute Editor", 20.0)
            --
            @label(font.clone(), "") Title
            --
            @wrap() Children [ {pages} ]
            --
            @wrap() Children [
                @button(font.clone(), "Save", Action::Save)
                --
                @button(font.clone(), "Discard & reload", Action::Discard)
            ]
            --
            @label(font.clone(), "") Notice
            --
            @{content}
            --
            FilterBar
            Node { display: Display::None }
            Children [ @search_field_scene(font, emoji, "Filter attribute editor rows", bsn! { Filter }) ]
        ]
    }
}

fn label(font: Handle<Font>, title: impl Into<String>) -> impl Scene {
    bsn! {
        @launcher_label_with_font(font, title, 15.0)
        TextLayout { linebreak: LineBreak::AnyCharacter }
        Pickable::IGNORE
    }
}

fn wrap() -> impl Scene {
    bsn! { Node { flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(6), align_items: AlignItems::Center } }
}

fn button(font: Handle<Font>, title: impl Into<String>, action: Action) -> impl Scene {
    let text = title.into();
    bsn! {
        @list_button(text.clone())
        action
        Node { max_width: percent(100), min_height: px(32), padding: {UiRect::horizontal(px(8))}, overflow: {Overflow::clip()} }
        on(activate)
        Children [ @list_label(font, text, 15.0) ]
    }
}

fn field(font: Handle<Font>, label: &'static str, kind: Field, text: String) -> impl Scene {
    let initial = TextEdit::Insert(text.into());
    bsn! {
        Node { align_items: AlignItems::Center, column_gap: px(8) }
        Children [
            @launcher_label_with_font(font.clone(), label, 15.0)
            --
            @FeathersTextInputContainer
            Node { min_width: px(0), flex_grow: 1.0 }
            InheritableFont { font, font_size: FontSize::Px(16.0) }
            Children [
                @FeathersTextInput
                kind
                AccessibleLabel(label)
                Node { min_width: px(0) }
                EditableText { pending_edits: {vec![initial]} }
            ]
        ]
    }
}

fn activate(
    event: On<Activate>,
    screen: Res<State<LocalScreen>>,
    menu: Res<LauncherMenu>,
    buttons: Query<(&Action, &InheritedVisibility)>,
    mut commands: Commands,
) {
    if let Ok((action, visible)) = buttons.get(event.entity)
        && visible.get()
        && *screen.get() == LocalScreen::Launcher
        && *menu == LauncherMenu::Dev(DevPage::Attributes)
    {
        commands.trigger(action.clone());
    }
}

fn apply_action(
    event: On<Action>,
    inputs: Query<(&Field, &EditableText)>,
    mut view: ResMut<View>,
    mut library: ResMut<AttributeLibrary>,
    mut pointer: ResMut<graph_view::PointerState>,
    mut placements: ResMut<graph_view::Placements>,
    mut notice: Single<&mut Text, With<Notice>>,
) {
    let action = event.event();
    let read = |field| {
        inputs
            .iter()
            .find(|(kind, _)| **kind == field)
            .map(|(_, text)| text.value().to_string().trim().to_owned())
    };
    let lib = &mut *library;
    let result = (|| -> Result<(), String> {
        if !matches!(action, Action::Discard)
            && view.mode == Mode::Edit
            && view.page == Page::Node
            && let Some(name) = view.inspected
            && let (Some(max), Some(default)) =
                (read(Field::Maximum(name)), read(Field::Default(name)))
        {
            if !max.is_empty()
                || !default.is_empty()
                || lib.graph.profile.attributes.contains_key(name)
            {
                let max = max
                    .parse()
                    .map_err(|_| "Maximum must be a nonnegative integer.")?;
                let default = if default.is_empty() {
                    u64::default()
                } else {
                    default
                        .parse()
                        .map_err(|_| "Default must be a nonnegative integer.")?
                };
                lib.graph.set_points(&lib.catalogue, name, max, default)?;
            }
        }
        match action {
            Action::Page(page) => view.page = *page,
            Action::Mode(mode) => {
                view.mode = *mode;
                view.page = Page::Node;
            }
            Action::Select(node, click) => {
                let mut click = *click;
                if view.mode == Mode::Edit
                    && let Some(name) = *node
                    && let Some(from) = pointer.pending.and_then(|edge| edge.predecessor(name))
                {
                    lib.graph.add_prerequisite(&lib.catalogue, name, from)?;
                    click = None;
                }
                // A catalogue entry awaiting its first definition is not a graph endpoint.
                if node.is_none_or(|name| lib.graph.analysis.nodes.contains_key(name)) {
                    pointer.select(&mut view.endpoints, *node, click);
                } else {
                    *pointer = default();
                }
                view.inspected = node.or(view.endpoints.end).or(view.endpoints.start);
                view.page = Page::Node;
            }
            Action::ReverseEdge | Action::DeleteEdge => {
                let ((from, to), _) = pointer.edge.ok_or("Select an edge first.")?;
                if !view.endpoints.allows(&lib.graph.analysis, (from, to)) {
                    return Err("The selected edge is outside the current path filter.".into());
                }
                if matches!(action, Action::ReverseEdge) {
                    lib.graph.reverse_prerequisite(&lib.catalogue, to, from)?;
                } else {
                    lib.graph.remove_prerequisite(&lib.catalogue, to, from)?;
                }
            }
            Action::Profile(name) => lib.select_profile(name)?,
            Action::Create => {
                lib.create_profile(&read(Field::ProfileName).ok_or("Missing profile name")?)?
            }
            Action::EditSave(id, assign) => lib.edit_save(*id, *assign)?,
            Action::Save => lib.save()?,
            Action::Discard => lib.discard()?,
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            if !matches!(action, Action::Select(..)) {
                *pointer = default();
            }
            if matches!(
                action,
                Action::Profile(_) | Action::Create | Action::EditSave(..) | Action::Discard
            ) {
                view.inspected = None;
                view.endpoints = default();
                *placements = default();
            }
            view.set_changed();
            notice.0 = match action {
                Action::Save => "Saved.".into(),
                Action::Create => "Profile created.".into(),
                _ => String::new(),
            };
        }
        Err(error) => notice.0 = error,
    }
}

fn rebuild(
    menu: Res<LauncherMenu>,
    view: Res<View>,
    library: Res<AttributeLibrary>,
    font: Res<LauncherFont>,
    body: Single<Entity, With<Body>>,
    mut title: Single<&mut Text, With<Title>>,
    mut buttons: Query<(&Action, &mut Highlight)>,
    mut filter: Single<(Entity, &mut Node, &mut Visibility), With<FilterBar>>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    if *menu != LauncherMenu::Dev(DevPage::Attributes) {
        return;
    }
    let initial = title.0.is_empty();
    if initial || library.is_changed() || menu.is_changed() {
        title.0 = library.title();
    }
    // Reordering sources also changes their displayed ranks. Never rebuild a
    // text field just because the user hid the editor or an edit was rejected.
    let refresh_ranks = library.is_changed() && view.page == Page::Node && view.mode == Mode::View;
    if !initial
        && !refresh_ranks
        && !view.is_changed()
        && !(menu.is_changed() && view.page == Page::Profiles)
    {
        return;
    }
    let (bar, node, visibility) = &mut *filter;
    super::show_node(node, visibility, view.page != Page::Node);
    for (action, mut highlight) in &mut buttons {
        match action {
            Action::Page(page) => highlight.selected = *page == view.page,
            Action::Mode(mode) => highlight.selected = *mode == view.mode,
            _ => {}
        }
    }
    if focus.get().is_some_and(|id| {
        parents
            .iter_ancestors(id)
            .any(|parent| parent == *body || (view.page == Page::Node && parent == *bar))
    }) {
        focus.clear();
    }
    commands.entity(*body).despawn_children();
    let font = &font.0;
    match view.page {
        Page::Node => {
            commands
                .spawn_scene(inspector(font.clone(), &library, &view))
                .insert(ChildOf(*body));
        }
        Page::Analysis => {
            commands
                .spawn_scene(analysis(font.clone(), &library))
                .insert(ChildOf(*body));
        }
        Page::Profiles => {
            commands
                .spawn_scene(profiles(font.clone(), &library))
                .insert(ChildOf(*body));
        }
    }
}

fn inspector(font: Handle<Font>, library: &AttributeLibrary, view: &View) -> impl Scene + use<> {
    let graph = &library.graph;
    let editing = view.mode == Mode::Edit;
    let endpoints = format!(
        "Start: {}\nEnd: {}",
        view.endpoints.start.unwrap_or("—"),
        view.endpoints.end.unwrap_or("—")
    );
    let selected = view
        .inspected
        .filter(|name| editing || graph.analysis.nodes.contains_key(name));
    let heading = selected.unwrap_or("Select a node");
    let definition = selected.and_then(|name| graph.profile.attributes.get(name));
    let values = selected.filter(|_| editing).map(|name| {
        let maximum = definition
            .map(|n| n.maximum.to_string())
            .unwrap_or_default();
        let default = definition
            .map(|n| n.default.to_string())
            .unwrap_or_default();
        bsn! {
            Node { flex_direction: FlexDirection::Column, row_gap: px(6) }
            Children [
                @field(font.clone(), "Maximum", Field::Maximum(name), maximum)
                --
                @field(font.clone(), "Default", Field::Default(name), default)
            ]
        }
    });
    let points = definition.filter(|_| !editing).map(|n| {
        label(
            font.clone(),
            format!("Maximum: {}\nDefault: {}", n.maximum, n.default),
        )
    });
    let details = selected.and_then(|name| {
        let node = graph.analysis.nodes.get(name)?;
        let kind = graph
            .profile
            .source_order
            .iter()
            .position(|s| s == name)
            .map_or_else(
                || format!("Depth: {}–{}", node.depth.shortest, node.depth.longest),
                |index| format!("Source #{}", index + 1),
            );
        let incoming = node
            .predecessors
            .iter()
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        let outgoing = node
            .successors
            .iter()
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        Some(label(
            font.clone(),
            format!(
                "{kind} · Minimum: 0\nPrerequisites ({}): {incoming}\nDependents ({}): {outgoing}",
                node.predecessors.len(),
                node.successors.len()
            ),
        ))
    });
    let mut actions = Vec::new();
    if editing {
        for name in library
            .catalogue
            .names()
            .filter(|n| !graph.analysis.nodes.contains_key(n))
        {
            actions.push(button(
                font.clone(),
                format!("Configure {name}"),
                Action::Select(Some(name), None),
            ));
        }
    }
    bsn! {
        Node { flex_direction: FlexDirection::Column, row_gap: px(10) }
        Children [
            @label(font.clone(), endpoints)
            --
            @launcher_label_with_font(font, heading, 18.0)
            --
            @{values}
            --
            @{points}
            --
            @{details}
            --
            @wrap() Children [ {actions} ]
        ]
    }
}

fn analysis(font: Handle<Font>, library: &AttributeLibrary) -> impl Scene + use<> {
    let dag = &library.graph.analysis;
    let longest = dag
        .longest_path
        .map_or_else(|| "—".to_owned(), |n| n.to_string());
    let summary = format!(
        "{} nodes · {} edges · {} components\n{} sources · {} sinks · {} isolated\n{} branches · {} merges · Longest path: {longest}\nTopological order: {}",
        dag.nodes.len(),
        dag.edge_count,
        dag.weak_component_count,
        dag.sources.len(),
        dag.sinks.len(),
        dag.isolated_count,
        dag.branch_count,
        dag.merge_count,
        dag.topological_order.join(", ")
    );
    let rows = dag.topological_order.iter().map(|&name| {
        let n = &dag.nodes[name];
        let search = Searchable(name.to_owned());
        let sources = n.sources.iter().copied().collect::<Vec<_>>().join(", ");
        let sinks = n.sinks.iter().copied().collect::<Vec<_>>().join(", ");
        let text = format!("{name}\nIn {} · Out {} · Neighbors {}\nAncestors {} · Descendants {}\nDepth {}–{} · Height {}–{}\nSources: {sources}\nSinks: {sinks}",
            n.predecessors.len(), n.successors.len(), n.predecessors.len() + n.successors.len(),
            n.ancestors.len(), n.descendants.len(), n.depth.shortest, n.depth.longest, n.height.shortest, n.height.longest);
        bsn! { @label(font.clone(), text) search }
    }).collect::<Vec<_>>();
    bsn! {
        Node { flex_direction: FlexDirection::Column, row_gap: px(12) }
        Children [ @label(font, summary) -- {rows} ]
    }
}

fn profiles(font: Handle<Font>, library: &AttributeLibrary) -> impl Scene + use<> {
    let (current, names) = library.profiles.names();
    let options = names.map(|name| {
        let search = Searchable(name.to_owned());
        let highlight = Highlight { selected: name == current, ..default() };
        bsn! { @button(font.clone(), name.to_owned(), Action::Profile(name.to_owned())) highlight search }
    }).collect::<Vec<_>>();
    let (headline, saves) =
        match SaveDirectory::executable().load_launcher_entries::<LocalSaveRecord>() {
            Ok(saves) => ("Independent save copies".to_owned(), saves),
            Err(error) => (error, Default::default()),
        };
    let rows = saves.into_iter().map(|(id, record)| {
        let assign = record.attribute_graph.is_none();
        let search = Searchable(record.name.clone());
        let action = if assign { format!("Assign {current} copy") } else { "Edit save copy".into() };
        let title = format!("{} · {id}", record.name);
        bsn! {
            Node { flex_direction: FlexDirection::Column, row_gap: px(4) }
            search
            Children [ @label(font.clone(), title) -- @button(font.clone(), action, Action::EditSave(id, assign)) ]
        }
    }).collect::<Vec<_>>();
    bsn! {
        Node { flex_direction: FlexDirection::Column, row_gap: px(8) }
        Children [
            @wrap() Children [ {options} ]
            --
            @field(font.clone(), "New profile", Field::ProfileName, String::new())
            --
            @button(font.clone(), "Duplicate selected profile", Action::Create)
            --
            @label(font, headline)
            --
            {rows}
        ]
    }
}

fn filter_rows(
    filter: Single<(Entity, Ref<SearchQuery>), With<Filter>>,
    mut rows: Query<(Entity, Ref<Searchable>, &mut Node, &mut Visibility)>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
) {
    let (input, query) = filter.into_inner();
    for (row, search, mut node, mut visibility) in &mut rows {
        if query.is_changed() || search.is_added() {
            sync_directory_row_visibility(
                row,
                &mut node,
                &mut visibility,
                query.matches(&search.0),
                input,
                &parents,
                &mut focus,
            );
        }
    }
}
