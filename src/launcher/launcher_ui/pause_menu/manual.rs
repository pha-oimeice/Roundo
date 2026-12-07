use std::{fs, path::Path};

use bevy::{
    camera::visibility::VisibilitySystems, input_focus::InputFocusSystems, prelude::*,
    scene::Scene, ui_widgets::Activate,
};
use roundo_infrastructure::mod_manager::asset_manager::markdown::MarkdownDocument;

use super::sync_pause_menu;
use crate::launcher::{
    bundled_assets_root,
    launcher_ui::{
        LauncherFont, category,
        highlight::Highlight,
        launcher_label_with_font, launcher_scroll_area_scene,
        markdown::MarkdownArticle,
        menu_rail::page_panel_scene,
        search::{SearchQuery, search_field_scene},
        show_node,
    },
    local_game::{LocalControl, LocalScreen},
};

pub(super) const TITLE: &str = "Manual";
const SELECT_ENTRY: &str = "Select an entry to read it.";

pub(super) struct ManualPlugin;

impl Plugin for ManualPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ManualState>()
            .add_systems(Startup, load_manual)
            .add_systems(
                Update,
                sync_manual
                    .after(sync_pause_menu)
                    .run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(
                PostUpdate,
                category::reset_hidden_page::<ManualPage, ManualState>
                    .after(VisibilitySystems::VisibilityPropagate)
                    .before(InputFocusSystems::FocusChangeEvents)
                    .run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(
                OnExit(LocalScreen::Game),
                |mut state: ResMut<ManualState>| {
                    *state = ManualState::default();
                },
            );
    }
}

#[derive(Resource)]
pub(super) struct ManualLibrary(Vec<ManualEntry>);

struct ManualEntry {
    name: String,
    article: MarkdownArticle,
}

fn load_manual(mut commands: Commands) {
    let directory = bundled_assets_root().join("manual");
    let library = read_manual(&directory).unwrap_or_else(|error| {
        panic!(
            "cannot initialize Manual from {}: {error}",
            directory.display()
        );
    });
    commands.insert_resource(library);
}

fn read_manual(directory: &Path) -> Result<ManualLibrary, String> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "md") {
            let file_type = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if !file_type.is_file() {
                return Err(format!("not a regular Markdown file: {}", path.display()));
            }
            paths.push(path);
        }
    }
    paths.sort_unstable();
    let entries = paths
        .into_iter()
        .map(|path| {
            let name = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .ok_or_else(|| format!("Markdown filename is not valid UTF-8: {}", path.display()))?
                .to_owned();
            let document = MarkdownDocument::load(&path).map_err(|error| error.to_string())?;
            let article = MarkdownArticle::from_document(document)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            Ok(ManualEntry { name, article })
        })
        .collect::<Result<_, String>>()?;
    Ok(ManualLibrary(entries))
}

#[derive(Resource, Default)]
struct ManualState {
    selected: Option<usize>,
    collapsed: bool,
    filtered_collapsed: bool,
}

#[derive(Clone, Component)]
enum ManualElement {
    Category,
    Entries,
    Entry(usize),
}

#[derive(Clone, Component, Default)]
pub(in crate::launcher::launcher_ui) struct ManualPage;

#[derive(Clone, Component, Default)]
struct ManualSearch;

#[derive(Clone, Component, Default)]
struct ManualIndicator;

#[derive(Clone, Component, Default)]
struct ManualArticle;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Detail {
    Prompt,
    Empty,
    NoMatch,
    Entry(usize),
}

pub(super) fn page_scene(
    library: &ManualLibrary,
    font: Handle<Font>,
    emoji: Handle<Font>,
) -> impl Scene + use<> {
    let entries = library
        .0
        .iter()
        .enumerate()
        .map(|(index, entry)| entry_scene(font.clone(), index, entry.name.clone()))
        .collect::<Vec<_>>();
    let list =
        launcher_scroll_area_scene(bsn_list! { @manual_category_scene(font.clone(), entries) });
    let footer = bsn_list! {
        @search_field_scene(font.clone(), emoji, "Search manual", bsn! { ManualSearch })
    };
    let detail = bsn_list! {
        @launcher_scroll_area_scene(bsn_list! {
            ManualArticle
            Node { flex_direction: FlexDirection::Column, row_gap: px(12), flex_shrink: 0.0, min_width: px(0) }
        })
    };
    let layout =
        bsn_list! { @category::layout_scene(font.clone(), "Category", list, footer, detail) };
    bsn! {
        @page_panel_scene(font, TITLE, layout)
        ManualPage
        Node {
            width: Val::Auto, flex_basis: px(0), flex_grow: 1.0,
            margin: {UiRect { left: percent(35), ..UiRect::all(px(12)) }},
        }
    }
}

fn entry_scene(font: Handle<Font>, index: usize, name: String) -> impl Scene {
    let entry = ManualElement::Entry(index);
    bsn! {
        @category::entry_scene(font, name)
        entry
        on(move |_: On<Activate>, mut state: ResMut<ManualState>| {
            state.selected = Some(index);
        })
    }
}

fn manual_category_scene(font: Handle<Font>, entries: Vec<impl Scene>) -> impl Scene {
    let group = ManualElement::Entries;
    let category = ManualElement::Category;
    bsn! {
        @category::group_scene(font, "Pages", bsn! { on(toggle_category) }, bsn! { ManualIndicator }, bsn! { group Children [ {entries} ] })
        category
    }
}

fn toggle_category(
    _: On<Activate>,
    search: Single<&SearchQuery, With<ManualSearch>>,
    mut state: ResMut<ManualState>,
) {
    let collapsed = if search.is_empty() {
        &mut state.collapsed
    } else {
        &mut state.filtered_collapsed
    };
    *collapsed = !*collapsed;
}

fn sync_manual(
    control: Res<LocalControl>,
    page: Single<(Entity, Ref<Node>), With<ManualPage>>,
    search: Single<Ref<SearchQuery>, With<ManualSearch>>,
    library: Res<ManualLibrary>,
    font: Res<LauncherFont>,
    mut state: ResMut<ManualState>,
    mut elements: Query<
        (
            &ManualElement,
            &mut Node,
            &mut Visibility,
            Option<&mut Highlight>,
        ),
        Without<ManualPage>,
    >,
    mut indicator: Single<&mut Text, With<ManualIndicator>>,
    article: Single<(Entity, &ChildOf), With<ManualArticle>>,
    mut scroll: Query<&mut ScrollPosition>,
    mut displayed: Local<Option<(Entity, Detail)>>,
    mut commands: Commands,
) {
    let (page, node) = page.into_inner();
    if *control != LocalControl::PauseMenu || node.display == Display::None {
        return;
    }
    if !(node.is_changed() || search.is_changed() || state.is_changed()) {
        return;
    }
    if search.is_changed() && state.filtered_collapsed {
        state.filtered_collapsed = false;
    }
    let collapsed = if search.is_empty() {
        state.collapsed
    } else {
        state.filtered_collapsed
    };
    let matches = |index: usize| search.matches(&library.0[index].name);
    let has_matches = (0..library.0.len()).any(matches);
    let selected = state.selected.filter(|&index| matches(index));
    for (element, mut node, mut visibility, highlight) in &mut elements {
        let (visible, active) = match *element {
            ManualElement::Category => (has_matches, false),
            ManualElement::Entries => (!collapsed, false),
            ManualElement::Entry(index) => (matches(index), selected == Some(index)),
        };
        show_node(&mut node, &mut visibility, visible);
        if let Some(mut highlight) = highlight
            && highlight.selected != active
        {
            highlight.selected = active;
        }
    }
    category::sync_indicator(&mut indicator, collapsed);
    let detail = if let Some(index) = selected {
        Detail::Entry(index)
    } else if library.0.is_empty() {
        Detail::Empty
    } else if !has_matches {
        Detail::NoMatch
    } else {
        Detail::Prompt
    };
    let (entity, viewport) = *article;
    if *displayed == Some((page, detail)) {
        return;
    }
    *displayed = Some((page, detail));
    scroll
        .get_mut(viewport.parent())
        .expect("Manual article scroll viewport")
        .0 = Vec2::ZERO;
    commands.entity(entity).despawn_related::<Children>();
    let message = match detail {
        Detail::Entry(index) => {
            library.0[index]
                .article
                .spawn(&mut commands, entity, &font.0);
            return;
        }
        Detail::Prompt => SELECT_ENTRY,
        Detail::Empty => "No Manual pages are installed.",
        Detail::NoMatch => "No Manual pages match your search.",
    };
    commands
        .spawn_scene(launcher_label_with_font(font.0.clone(), message, 18.0))
        .insert(ChildOf(entity));
}
