use bevy::{
    ecs::template::FromTemplate,
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    scene::{Scene, SceneList},
    ui_widgets::Activate,
};
use roundo_player::{Player, PlayerRegistry};

use super::super::{
    config_store::ClientConfigStore,
    local_game::{LocalControl, LocalPlayer, LocalScreen},
};
use super::{
    LauncherFont, MenuEmojiFont,
    cursor_motion::CursorMotion,
    launcher_scroll_area_scene, menu_emoji_scene, menu_icons,
    menu_navigation::MenuBack,
    menu_rail::{self, RailSide},
    show_node,
};

mod avatar;

pub(super) struct GameMenuPlugin;

impl Plugin for GameMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(LocalScreen::Game), spawn_game_menu)
            .add_systems(
                Update,
                (back_from_game_menu, sync_game_menu, avatar::sync_avatar)
                    .chain()
                    .run_if(in_state(LocalScreen::Game)),
            );
    }
}

#[derive(Clone, Component, Default)]
struct GameMenu {
    open_page: Option<OpenPage>,
}

#[derive(Clone, Copy)]
struct OpenPage {
    opener: Entity,
    page: Entity,
}

#[derive(Clone, Component, Default)]
struct AvatarButton;

#[derive(Component, FromTemplate)]
struct PageButton(Entity);

#[derive(Clone, Component, Default)]
struct GameMenuPage;

fn spawn_game_menu(
    mut commands: Commands,
    font: Res<LauncherFont>,
    emoji_font: Res<MenuEmojiFont>,
    config: Res<ClientConfigStore>,
    player: Res<LocalPlayer>,
    registry: Res<PlayerRegistry>,
    players: Query<&Player>,
) {
    let font = font.0.clone();
    let emoji_font = emoji_font.0.clone();
    let player_name = registry
        .player_entity(player.id)
        .and_then(|entity| players.get(entity).ok())
        .expect("active local player instance")
        .name
        .clone();
    let side = RailSide::Left;
    commands
        .spawn_scene(bsn! {
            @menu_rail::overlay_scene(side)
            // Keep the avatar page usable if a narrow window brings it over Inventory.
            ZIndex(1)
            GameMenu
            Children [
                // The rail stacks above the page so its hover labels stay visible.
                @menu_rail::rail_scene(side)
                ZIndex(1)
                Children [
                    @menu_rail::button_scene(side, font.clone(), "Avatar", menu_emoji_scene(emoji_font, menu_icons::AVATAR, 27.0))
                    AvatarButton
                    PageButton(#AvatarPage)
                    on(open_page)
                ]
                --
                #AvatarPage
                @avatar::page_scene(font, player_name, &config.settings().character)
            ]
        })
        .insert(DespawnOnExit(LocalScreen::Game));
}

fn page_panel_scene(
    font: Handle<Font>,
    title: impl Into<String>,
    contents: impl SceneList,
) -> impl Scene {
    let scroll = bsn_list! { @launcher_scroll_area_scene(contents) };
    bsn! {
        @menu_rail::page_panel_scene(font, title, scroll)
        GameMenuPage
    }
}

fn open_page(
    event: On<Activate>,
    control: Res<LocalControl>,
    buttons: Query<&PageButton>,
    mut menu: Single<&mut GameMenu>,
    mut pages: Query<(Entity, &mut Node, &mut Visibility), With<GameMenuPage>>,
) {
    if !control.game_menu_open() {
        return;
    }
    let page = buttons.get(event.entity).expect("game menu page button").0;
    assert!(pages.contains(page), "game menu button must target a page");
    for (entity, mut node, mut visibility) in &mut pages {
        show_node(&mut node, &mut visibility, entity == page);
    }
    menu.open_page = Some(OpenPage {
        opener: event.entity,
        page,
    });
}

fn back_from_game_menu(
    back: Res<MenuBack>,
    mut control: ResMut<LocalControl>,
    mut menu: Single<&mut GameMenu>,
    mut pages: Query<(&mut Node, &mut Visibility), With<GameMenuPage>>,
    mut focus: ResMut<InputFocus>,
) {
    let LocalControl::GameMenu { inventory_open } = *control else {
        return;
    };
    if !back.0 {
        return;
    }
    if let Some(open) = menu.open_page.take() {
        let (mut node, mut visibility) = pages.get_mut(open.page).expect("open game menu page");
        show_node(&mut node, &mut visibility, false);
        focus.set(open.opener, FocusCause::Auto);
    } else {
        *control = if inventory_open {
            LocalControl::Inventory
        } else {
            LocalControl::Playing
        };
    }
}

fn sync_game_menu(
    control: Res<LocalControl>,
    menu: Single<(&mut Node, &mut Visibility), With<GameMenu>>,
    avatar: Single<Entity, With<AvatarButton>>,
    mut focus: ResMut<InputFocus>,
    mut cursor: ResMut<CursorMotion>,
) {
    let show = control.game_menu_open();
    let (mut node, mut visibility) = menu.into_inner();
    if show == (node.display != Display::None) {
        return;
    }
    show_node(&mut node, &mut visibility, show);
    if show {
        focus.set(*avatar, FocusCause::Auto);
        if !control.inventory_open() {
            cursor.slide_to(*avatar);
        }
    } else {
        focus.clear();
        if *control == LocalControl::Playing {
            cursor.recenter();
        }
    }
}
