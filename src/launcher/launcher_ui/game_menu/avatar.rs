use bevy::{prelude::*, scene::Scene, ui_widgets::Activate};
use roundo_infrastructure::user_config::ClientCharacterSettingsConfig;

use super::{GameMenu, body_panel_scene};
use crate::launcher::{
    config_store::ClientConfigStore,
    launcher_ui::{category, highlight::Highlight, launcher_label_with_font, panel_heading_scene},
    local_game::{AvatarModelSelection, LocalControl},
};

#[derive(Clone, Component, Default)]
pub(super) struct AvatarPage;

#[derive(Clone, Component)]
pub(super) struct AvatarModelButton(String);

#[derive(Clone, Component, Default)]
pub(super) struct AvatarModelStatus;

pub(super) fn page_scene(
    font: Handle<Font>,
    player_name: String,
    character: &ClientCharacterSettingsConfig,
) -> impl Scene + use<> {
    let entries = character
        .models
        .iter()
        .map(|(id, model)| entry_scene(font.clone(), id.clone(), model.name.clone()))
        .collect::<Vec<_>>();
    let panel = body_panel_scene(
        font.clone(),
        player_name,
        bsn_list! {
            Node { flex_direction: FlexDirection::Column, row_gap: px(6), flex_shrink: 0.0 }
            Children [
                @panel_heading_scene(font.clone(), "Avatar Models")
                --
                @launcher_label_with_font(font, "", 15.0)
                AvatarModelStatus
                --
                {entries}
            ]
        },
    );
    bsn! {
        @{panel}
        AvatarPage
    }
}

fn entry_scene(font: Handle<Font>, id: String, name: String) -> impl Scene {
    let button = AvatarModelButton(id);
    bsn! {
        @category::entry_scene(font, name)
        button
        on(select_model)
    }
}

fn select_model(
    event: On<Activate>,
    control: Res<LocalControl>,
    menu: Single<&GameMenu>,
    page: Single<Entity, With<AvatarPage>>,
    buttons: Query<&AvatarModelButton>,
    config: Res<ClientConfigStore>,
    server: Res<AssetServer>,
    mut selection: ResMut<AvatarModelSelection>,
    mut commands: Commands,
) {
    if *control != LocalControl::GameMenu || !menu.open_page.is_some_and(|open| open.page == *page)
    {
        return;
    }
    let AvatarModelButton(id) = buttons.get(event.entity).expect("avatar model button");
    if let Err(message) =
        selection.request(id, &config.settings().character, &server, &mut commands)
    {
        error!("{message}");
        selection.error = Some(message);
    }
}

pub(super) fn sync_models(
    control: Res<LocalControl>,
    menu: Single<&GameMenu>,
    page: Single<Entity, With<AvatarPage>>,
    config: Res<ClientConfigStore>,
    selection: Res<AvatarModelSelection>,
    mut buttons: Query<(&AvatarModelButton, &mut Highlight)>,
    mut status: Single<&mut Text, With<AvatarModelStatus>>,
) {
    if *control != LocalControl::GameMenu || !menu.open_page.is_some_and(|open| open.page == *page)
    {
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
