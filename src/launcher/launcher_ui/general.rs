use bevy::{
    camera::visibility::VisibilitySystems, input_focus::InputFocusSystems, prelude::*,
    scene::Scene, ui_widgets::Activate,
};
use roundo_infrastructure::user_config::{ClientOptionCategory, ClientSettingsConfig};

use super::{
    ClientConfigStore, category_entry_button, category_header_button, category_sidebar_scene,
    graphics::{RENDER_RADIUS_LABEL, voxel_settings_scene},
    highlight::Highlight,
    launcher_label_with_font, launcher_scroll_area_scene, list_label, panel_heading_scene,
    reset_hidden_option_page,
    search::{SearchQuery, search_field_scene},
    show_node,
};

const GRAPHICS: &str = "Graphics";
const AUDIO: &str = "Audio";
const VOXEL: &str = "Voxel";

pub(super) struct GeneralPlugin;

impl Plugin for GeneralPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GeneralState>()
            .add_systems(Update, update_general)
            .add_systems(
                PostUpdate,
                reset_hidden_option_page::<GeneralPage, GeneralState>
                    .after(VisibilitySystems::VisibilityPropagate)
                    .before(InputFocusSystems::FocusChangeEvents),
            );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsPage {
    Voxel,
    Audio,
}

#[derive(Resource, Default)]
struct GeneralState {
    selected: Option<SettingsPage>,
    filtered_graphics_collapsed: bool,
    error: String,
}

#[derive(Clone, Copy, Component, Default)]
enum GeneralElement {
    #[default]
    GraphicsCategory,
    GraphicsEntries,
    VoxelEntry,
    AudioCategory,
    Page(SettingsPage),
}

#[derive(Clone, Component, Default)]
struct GraphicsIndicator;

#[derive(Clone, Component, Default)]
struct GeneralSearch;

#[derive(Clone, Component, Default)]
struct GeneralPage;

#[derive(Clone, Component, Default)]
struct GeneralStatus;

pub(super) fn general_scene(
    settings: &ClientSettingsConfig,
    font: Handle<Font>,
    emoji: Handle<Font>,
) -> impl Scene {
    let radius = settings.world.chunk_view_distance as i32;
    let categories = launcher_scroll_area_scene(bsn_list! {
        @graphics_category_scene(font.clone())
        --
        @category_header_button(AUDIO)
        GeneralElement::AudioCategory
        on(select_audio)
        Children [ @list_label(font.clone(), AUDIO, 16.0) ]
    });
    bsn! {
        GeneralPage
        Node { flex_grow: 1.0, min_height: px(0), min_width: px(0), column_gap: px(12) }
        Children [
            @category_sidebar_scene()
            Children [
                @panel_heading_scene(font.clone(), "Category")
                --
                @{categories}
                --
                @launcher_label_with_font(font.clone(), "", 13.0)
                GeneralStatus
                Node { display: Display::None }
                --
                @search_field_scene(font.clone(), emoji, "Search settings", bsn! { GeneralSearch })
            ]
            --
            Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(0), min_height: px(0), flex_direction: FlexDirection::Column }
            Children [
                @voxel_settings_scene(font.clone(), radius)
                GeneralElement::Page(SettingsPage::Voxel)
                Node { display: Display::None }
                Visibility::Hidden
                --
                @launcher_label_with_font(font, "No audio settings available.", 18.0)
                GeneralElement::Page(SettingsPage::Audio)
                Node { display: Display::None }
                Visibility::Hidden
            ]
        ]
    }
}

fn graphics_category_scene(font: Handle<Font>) -> impl Scene {
    bsn! {
        GeneralElement::GraphicsCategory
        Node { flex_direction: FlexDirection::Column, flex_shrink: 0.0 }
        Children [
            @category_header_button(GRAPHICS)
            on(toggle_graphics)
            Children [
                @list_label(font.clone(), GRAPHICS, 16.0)
                --
                @list_label(font.clone(), "−", 18.0)
                GraphicsIndicator
            ]
            --
            GeneralElement::GraphicsEntries
            Node { flex_direction: FlexDirection::Column }
            Children [
                @category_entry_button(VOXEL)
                GeneralElement::VoxelEntry
                on(select_voxel)
                Children [ @list_label(font, VOXEL, 15.0) ]
            ]
        ]
    }
}

fn toggle_graphics(
    _: On<Activate>,
    search: Single<&SearchQuery, With<GeneralSearch>>,
    mut state: ResMut<GeneralState>,
    mut config: ResMut<ClientConfigStore>,
) {
    if search.is_empty() {
        state.error = config
            .toggle_option_category(ClientOptionCategory::Graphics)
            .err()
            .unwrap_or_default();
    } else {
        state.filtered_graphics_collapsed = !state.filtered_graphics_collapsed;
    }
}

fn select_voxel(_: On<Activate>, mut state: ResMut<GeneralState>) {
    state.selected = Some(SettingsPage::Voxel);
}

fn select_audio(_: On<Activate>, mut state: ResMut<GeneralState>) {
    state.selected = Some(SettingsPage::Audio);
}

fn update_general(
    search: Single<Ref<SearchQuery>, With<GeneralSearch>>,
    mut state: ResMut<GeneralState>,
    config: Res<ClientConfigStore>,
    mut elements: Query<(
        &GeneralElement,
        &mut Node,
        &mut Visibility,
        Option<&mut Highlight>,
    )>,
    mut indicator: Single<&mut Text, (With<GraphicsIndicator>, Without<GeneralStatus>)>,
    mut status: Single<(&mut Text, &mut Node), (With<GeneralStatus>, Without<GeneralElement>)>,
) {
    if !(search.is_changed() || state.is_changed() || config.is_changed()) {
        return;
    }
    status.0.0.clone_from(&state.error);
    status.1.display = if state.error.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    if search.is_changed() && state.filtered_graphics_collapsed {
        state.filtered_graphics_collapsed = false;
    }
    let voxel_matches =
        search.matches(GRAPHICS) || search.matches(VOXEL) || search.matches(RENDER_RADIUS_LABEL);
    let audio_matches = search.matches(AUDIO);
    let collapsed = if search.is_empty() {
        config.settings().ui.graphics_collapsed
    } else {
        state.filtered_graphics_collapsed
    };
    let selected = state.selected.filter(|page| match page {
        SettingsPage::Voxel => voxel_matches,
        SettingsPage::Audio => audio_matches,
    });
    for (element, mut node, mut visibility, highlight) in &mut elements {
        let (show, active) = match element {
            GeneralElement::GraphicsCategory => (voxel_matches, false),
            GeneralElement::GraphicsEntries => (!collapsed, false),
            GeneralElement::VoxelEntry => (true, selected == Some(SettingsPage::Voxel)),
            GeneralElement::AudioCategory => (audio_matches, false),
            GeneralElement::Page(page) => (selected == Some(*page), false),
        };
        show_node(&mut node, &mut visibility, show);
        if let Some(mut highlight) = highlight
            && highlight.selected != active
        {
            highlight.selected = active;
        }
    }
    let symbol = if collapsed { "+" } else { "−" };
    if indicator.0 != symbol {
        indicator.0 = symbol.into();
    }
}
