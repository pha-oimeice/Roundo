use bevy::{
    prelude::*,
    scene::{Scene, SceneList},
    ui_widgets::{Activate, Button},
};
use roundo_infrastructure::user_config::ClientCharacterSettingsConfig;

use super::{GameMenu, body_panel_scene};
use crate::launcher::{
    config_store::ClientConfigStore,
    launcher_ui::{category, highlight::Highlight, launcher_label_with_font, show_node},
    local_game::{AvatarAnimationPreview, AvatarModelSelection, LocalControl, LocalView},
};

#[derive(Clone, Component, Default)]
pub(super) struct AvatarPage;

#[derive(Clone, Component)]
pub(super) struct AvatarModelButton(String);

#[derive(Clone, Component)]
struct AvatarAnimationButton(String);

#[derive(Clone, Component, Default)]
pub(super) struct AvatarModelStatus;

#[derive(Clone, Copy, Component, PartialEq, Eq)]
enum AvatarSection {
    Models,
    Animation,
}

pub(super) fn page_scene(
    font: Handle<Font>,
    player_name: String,
    character: &ClientCharacterSettingsConfig,
) -> impl Scene + use<> {
    let models = character
        .models
        .iter()
        .map(|(id, model)| model_entry_scene(font.clone(), id.clone(), model.name.clone()))
        .collect::<Vec<_>>();
    let actions = character
        .animations
        .actions
        .keys()
        .map(|id| animation_entry_scene(font.clone(), id.clone()))
        .collect::<Vec<_>>();
    let panel = body_panel_scene(
        font.clone(),
        player_name,
        bsn_list! {
            Node { flex_direction: FlexDirection::Column, row_gap: px(6), flex_shrink: 0.0 }
            Children [
                @launcher_label_with_font(font.clone(), "", 15.0)
                AvatarModelStatus
                --
                @section_scene(font.clone(), "Models", AvatarSection::Models, bsn_list! { {models} })
                --
                @section_scene(font, "Animation", AvatarSection::Animation, bsn_list! { {actions} })
            ]
        },
    );
    bsn! {
        @{panel}
        AvatarPage
    }
}

fn section_scene(
    font: Handle<Font>,
    title: &'static str,
    section: AvatarSection,
    entries: impl SceneList,
) -> impl Scene {
    category::group_scene(
        font,
        title,
        bsn! { section on(toggle_section) },
        bsn! { section },
        bsn! { section Children [ {entries} ] },
    )
}

fn toggle_section(
    event: On<Activate>,
    control: Res<LocalControl>,
    menu: Single<&GameMenu>,
    page: Single<Entity, With<AvatarPage>>,
    headers: Query<&AvatarSection, With<Button>>,
    mut lists: Query<
        (&AvatarSection, &mut Node, &mut Visibility),
        (Without<Button>, Without<Text>),
    >,
    mut indicators: Query<(&AvatarSection, &mut Text)>,
) {
    if !is_open(*control, &menu, *page) {
        return;
    }
    let section = headers.get(event.entity).expect("avatar section header");
    let (_, mut node, mut visibility) = lists
        .iter_mut()
        .find(|(list, ..)| *list == section)
        .expect("avatar section list");
    let (_, mut indicator) = indicators
        .iter_mut()
        .find(|(label, _)| *label == section)
        .expect("avatar section indicator");
    let collapsed = node.display != Display::None;
    show_node(&mut node, &mut visibility, !collapsed);
    category::sync_indicator(&mut indicator, collapsed);
}

fn is_open(control: LocalControl, menu: &GameMenu, page: Entity) -> bool {
    control == LocalControl::GameMenu && menu.open_page.is_some_and(|open| open.page == page)
}

fn model_entry_scene(font: Handle<Font>, id: String, name: String) -> impl Scene {
    let button = AvatarModelButton(id);
    bsn! {
        @category::entry_scene(font, name)
        button
        on(select_model)
    }
}

fn animation_entry_scene(font: Handle<Font>, id: String) -> impl Scene {
    let button = AvatarAnimationButton(id.clone());
    bsn! {
        @category::entry_scene(font, id)
        button
        on(play_animation)
    }
}

fn play_animation(
    event: On<Activate>,
    control: Res<LocalControl>,
    menu: Single<&GameMenu>,
    page: Single<Entity, With<AvatarPage>>,
    buttons: Query<(&AvatarAnimationButton, &InheritedVisibility)>,
    mut preview: AvatarAnimationPreview,
) {
    if !is_open(*control, &menu, *page) {
        return;
    }
    let (AvatarAnimationButton(id), visible) =
        buttons.get(event.entity).expect("avatar animation button");
    if visible.get()
        && let Err(message) = preview.play_once(id)
    {
        error!("Cannot preview animation: {message}");
    }
}

fn select_model(
    event: On<Activate>,
    control: Res<LocalControl>,
    menu: Single<&GameMenu>,
    page: Single<Entity, With<AvatarPage>>,
    buttons: Query<(&AvatarModelButton, &InheritedVisibility)>,
    config: Res<ClientConfigStore>,
    server: Res<AssetServer>,
    mut selection: ResMut<AvatarModelSelection>,
    mut commands: Commands,
) {
    if !is_open(*control, &menu, *page) {
        return;
    }
    let (AvatarModelButton(id), visible) = buttons.get(event.entity).expect("avatar model button");
    if !visible.get() {
        return;
    }
    if let Err(message) =
        selection.request(id, &config.settings().character, &server, &mut commands)
    {
        error!("{message}");
        selection.error = Some(message);
    }
}

pub(super) fn sync_avatar(
    control: Res<LocalControl>,
    menu: Single<&GameMenu>,
    page: Single<Entity, With<AvatarPage>>,
    config: Res<ClientConfigStore>,
    selection: Res<AvatarModelSelection>,
    view: Option<Single<&mut LocalView>>,
    mut buttons: Query<(&AvatarModelButton, &mut Highlight)>,
    mut status: Single<&mut Text, With<AvatarModelStatus>>,
) {
    let open = is_open(*control, &menu, *page);
    if let Some(mut view) = view
        && view.avatar_preview != open
    {
        view.avatar_preview = open;
    }
    if !open {
        return;
    }
    let models = &config.settings().character.models;
    let active = selection
        .active
        .as_ref()
        .expect("open Avatar page has an active model");
    let mut message = format!("Current: {}", models[&active.id].name);
    if let Some(pending) = &selection.pending {
        message.push_str(&format!("\nLoading {}…", models[&pending.id].name));
    }
    if let Some(error) = &selection.error {
        message.push('\n');
        message.push_str(error);
    }
    if status.0 != message {
        status.0 = message;
    }
    for (button, mut highlight) in &mut buttons {
        let selected = active.id == button.0;
        if highlight.selected != selected {
            highlight.selected = selected;
        }
    }
}
