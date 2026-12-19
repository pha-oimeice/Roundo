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
            .add_systems(
                Update,
                (rebuild, filter_rows, graph_view::sync)
                    .chain()
                    .run_if(in_state(LocalScreen::Launcher)),
            );
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Page {
    #[default]
    Attributes,
    Graph,
    Sources,
    Analysis,
    Profiles,
}

#[derive(Default, Resource)]
struct View {
    page: Page,
    selected: Option<&'static str>,
}

#[derive(Clone, Component)]
enum Action {
    Page(Page),
    Pick(&'static str),
    Toggle(&'static str, &'static str),
    Move(String, isize),
    Profile(String),
    Create,
    EditSave(LauncherEntryId, bool),
    Save,
    Discard,
}

#[derive(Clone, Copy, Component, PartialEq)]
enum Field {
    Maximum,
    Default,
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
#[derive(Clone, Component)]
struct Searchable(String);

pub(super) fn scene(font: Handle<Font>, emoji: Handle<Font>) -> impl Scene {
    let pages = [
        (Page::Attributes, "Attributes"),
        (Page::Graph, "Graph"),
        (Page::Sources, "Sources"),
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
            @search_field_scene(font, emoji, "Filter attribute editor rows", bsn! { Filter })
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
    inputs: Query<(&Field, &EditableText)>,
    mut view: ResMut<View>,
    mut library: ResMut<AttributeLibrary>,
    mut notice: Single<&mut Text, With<Notice>>,
) {
    let Ok((action, visible)) = buttons.get(event.entity) else {
        return;
    };
    if *screen.get() != LocalScreen::Launcher
        || *menu != LauncherMenu::Dev(DevPage::Attributes)
        || !visible.get()
    {
        return;
    }
    let read = |field| {
        inputs
            .iter()
            .find(|(kind, _)| **kind == field)
            .map(|(_, text)| text.value().to_string().trim().to_owned())
    };
    let lib = &mut *library;
    let result = (|| -> Result<(), String> {
        if !matches!(action, Action::Discard)
            && view.page == Page::Attributes
            && let Some(name) = view.selected
            && let (Some(max), Some(default)) = (read(Field::Maximum), read(Field::Default))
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
            Action::Pick(name) => {
                view.selected = Some(name);
                if !matches!(view.page, Page::Graph | Page::Attributes) {
                    view.page = Page::Attributes;
                }
            }
            Action::Toggle(name, predecessor) => {
                lib.graph
                    .toggle_prerequisite(&lib.catalogue, name, predecessor)?
            }
            Action::Move(name, offset) => lib.graph.move_source(name, *offset)?,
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
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    if *menu != LauncherMenu::Dev(DevPage::Attributes) || !(view.is_changed() || menu.is_changed())
    {
        return;
    }
    // Keep uncommitted text when merely hiding and reopening the panel.
    if !view.is_changed() && !title.0.is_empty() && view.page != Page::Profiles {
        return;
    }
    title.0 = library.title();
    for (action, mut highlight) in &mut buttons {
        if let Action::Page(page) = action {
            highlight.selected = *page == view.page;
        }
    }
    if focus
        .get()
        .is_some_and(|id| parents.iter_ancestors(id).any(|parent| parent == *body))
    {
        focus.clear();
    }
    commands.entity(*body).despawn_children();
    let font = &font.0;
    match view.page {
        Page::Attributes | Page::Graph => {
            commands
                .spawn_scene(attributes(font.clone(), &library, &view))
                .insert(ChildOf(*body));
        }
        Page::Sources => {
            commands
                .spawn_scene(sources(font.clone(), &library))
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

fn attributes(font: Handle<Font>, library: &AttributeLibrary, view: &View) -> impl Scene + use<> {
    let graph = &library.graph;
    let edit_edges = view.page == Page::Graph;
    let rows = library
        .catalogue
        .names()
        .filter(|name| !edit_edges || graph.analysis.nodes.contains_key(name))
        .map(|name| {
            let text = if edit_edges {
                let node = &graph.analysis.nodes[name];
                if node.predecessors.is_empty() {
                    format!("{name} · Source")
                } else {
                    format!(
                        "{name} ← {}",
                        node.predecessors
                            .iter()
                            .copied()
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            } else if let Some(node) = graph.profile.attributes.get(name) {
                format!("{name} · max {} · default {}", node.maximum, node.default)
            } else {
                format!("{name} · not configured")
            };
            let search = Searchable(text.clone());
            let highlight = Highlight {
                selected: view.selected == Some(name),
                ..default()
            };
            bsn! { @button(font.clone(), text, Action::Pick(name)) search highlight }
        })
        .collect::<Vec<_>>();
    let selected = view
        .selected
        .filter(|name| !edit_edges || graph.analysis.nodes.contains_key(name));
    let heading = selected.map_or_else(
        || "Select an attribute".to_owned(),
        |name| {
            if edit_edges {
                format!("{name} · toggle direct prerequisites")
            } else {
                format!("{name} · minimum 0")
            }
        },
    );
    let points = selected.filter(|_| !edit_edges).map(|name| {
        let node = graph.profile.attributes.get(name);
        let maximum = node.map(|n| n.maximum.to_string()).unwrap_or_default();
        let default = node.map(|n| n.default.to_string()).unwrap_or_default();
        bsn! {
            Node { flex_direction: FlexDirection::Column, row_gap: px(6) }
            Children [
                @field(font.clone(), "Maximum", Field::Maximum, maximum)
                --
                @field(font.clone(), "Default", Field::Default, default)
            ]
        }
    });
    let options = selected
        .filter(|_| edit_edges)
        .into_iter()
        .flat_map(|name| {
            graph
                .analysis
                .nodes
                .keys()
                .copied()
                .filter(move |&p| p != name)
                .map(move |p| (name, p))
        })
        .map(|(name, p)| {
            let enabled = graph.analysis.nodes[name].predecessors.contains(p);
            let text = format!("{} {p}", if enabled { "−" } else { "+" });
            let highlight = Highlight {
                selected: enabled,
                ..default()
            };
            bsn! { @button(font.clone(), text, Action::Toggle(name, p)) highlight }
        })
        .collect::<Vec<_>>();
    bsn! {
        Node { flex_direction: FlexDirection::Column, row_gap: px(8) }
        Children [
            @label(font.clone(), heading)
            --
            @{points}
            --
            @wrap() Children [ {options} ]
            --
            Node { flex_direction: FlexDirection::Column, row_gap: px(4) } Children [ {rows} ]
        ]
    }
}

fn sources(font: Handle<Font>, library: &AttributeLibrary) -> impl Scene + use<> {
    let order = &library.graph.profile.source_order;
    let rows = order
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let search = Searchable(name.clone());
            let text = format!("{}. {name}", index + 1);
            let moves = [(-1, "Up"), (1, "Down")]
                .into_iter()
                .filter(|(offset, _)| {
                    index
                        .checked_add_signed(*offset)
                        .is_some_and(|i| i < order.len())
                })
                .map(|(offset, title)| {
                    button(font.clone(), title, Action::Move(name.clone(), offset))
                })
                .collect::<Vec<_>>();
            bsn! { @wrap() search Children [ @label(font.clone(), text) -- {moves} ] }
        })
        .collect::<Vec<_>>();
    bsn! {
        Node { flex_direction: FlexDirection::Column, row_gap: px(8) }
        Children [ @label(font, "Source order · new sources are appended") -- {rows} ]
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
