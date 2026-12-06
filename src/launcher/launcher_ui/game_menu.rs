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
    BACKGROUND, LauncherFont, MenuEmojiFont, SIDEBAR, content_header_divider_scene,
    cursor_motion::CursorMotion,
    launcher_label_with_font, launcher_scroll_area_scene, menu_emoji_scene, menu_icons,
    menu_navigation::MenuBack,
    menu_rail::{self, RailSide},
    show_node,
};

mod avatar;
mod life;
mod manual;
mod owned_bodies;
use owned_bodies::BodyKind;

pub(super) struct GameMenuPlugin;

impl Plugin for GameMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(manual::ManualPlugin)
            .add_systems(OnEnter(LocalScreen::Game), spawn_game_menu)
            .add_systems(
                Update,
                (
                    back_from_game_menu,
                    sync_game_menu,
                    avatar::sync_avatar,
                    life::sync_lives,
                    owned_bodies::sync_owned_bodies,
                )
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
    manual_library: Res<manual::ManualLibrary>,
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
    let manual = manual::page_scene(&manual_library, font.clone(), emoji_font.clone());
    commands
        .spawn_scene(bsn! {
            @menu_rail::overlay_scene(side)
            // Keep the concept pages usable if a narrow window brings them over Inventory.
            ZIndex(1)
            GameMenu
            Children [
                // The rail stacks above the page so its hover labels stay visible.
                @menu_rail::rail_scene(side)
                ZIndex(1)
                Children [
                    @menu_rail::button_scene(side, font.clone(), "Avatar", menu_emoji_scene(emoji_font.clone(), menu_icons::AVATAR, 27.0))
                    AvatarButton
                    PageButton(#AvatarPage)
                    on(open_page)
                    --
                    @menu_rail::button_scene(side, font.clone(), life::TITLE, menu_emoji_scene(emoji_font.clone(), menu_icons::LIFE, 27.0))
                    PageButton(#LifePage)
                    on(open_page)
                    --
                    @menu_rail::button_scene(side, font.clone(), BodyKind::Intent.title(), menu_emoji_scene(emoji_font.clone(), menu_icons::INTENT, 27.0))
                    PageButton(#IntentBodyPage)
                    on(open_page)
                    --
                    @menu_rail::button_scene(side, font.clone(), BodyKind::Execution.title(), menu_emoji_scene(emoji_font.clone(), menu_icons::EXECUTION, 27.0))
                    PageButton(#ExecutionBodyPage)
                    on(open_page)
                    --
                    @menu_rail::button_scene(side, font.clone(), BodyKind::Record.title(), menu_emoji_scene(emoji_font.clone(), menu_icons::RECORD, 27.0))
                    PageButton(#RecordBodyPage)
                    on(open_page)
                    --
                    Node { flex_grow: 1.0 }
                    Pickable::IGNORE
                    --
                    @menu_rail::button_scene(side, font.clone(), manual::TITLE, menu_emoji_scene(emoji_font, menu_icons::MANUAL, 27.0))
                    PageButton(#ManualPage)
                    on(open_page)
                ]
                --
                #AvatarPage
                @avatar::page_scene(font.clone(), player_name, &config.settings().character)
                --
                #LifePage
                @life::page_scene(font.clone())
                --
                #IntentBodyPage
                @owned_bodies::page_scene(font.clone(), BodyKind::Intent)
                --
                #ExecutionBodyPage
                @owned_bodies::page_scene(font.clone(), BodyKind::Execution)
                --
                #RecordBodyPage
                @owned_bodies::page_scene(font, BodyKind::Record)
                --
                #ManualPage
                @{manual}
            ]
        })
        .insert(DespawnOnExit(LocalScreen::Game));
}

fn body_panel_scene(
    font: Handle<Font>,
    title: impl Into<String>,
    contents: impl SceneList,
) -> impl Scene {
    page_panel_scene(
        font,
        title,
        bsn_list! { @launcher_scroll_area_scene(contents) },
    )
}

fn page_panel_scene(
    font: Handle<Font>,
    title: impl Into<String>,
    contents: impl SceneList,
) -> impl Scene {
    bsn! {
        GameMenuPage
        Visibility::Hidden
        Node {
            display: Display::None, min_width: px(0), min_height: px(0),
            width: percent(30), flex_shrink: 0.0,
            flex_direction: FlexDirection::Column, row_gap: px(12),
            margin: {UiRect::all(px(12))}, padding: {UiRect::all(px(16))},
            border_radius: {BorderRadius::all(px(8))}, overflow: {Overflow::clip()},
        }
        BackgroundColor(BACKGROUND)
        Children [
            @launcher_label_with_font(font, title, 20.0)
            --
            @content_header_divider_scene()
            --
            {contents}
        ]
    }
}

fn body_row_scene(font: Handle<Font>, label: String) -> impl Scene {
    bsn! {
        Node {
            align_items: AlignItems::Center, min_height: px(36), flex_shrink: 0.0,
            padding: {UiRect::axes(px(10), px(6))}, border_radius: {BorderRadius::all(px(4))},
        }
        BackgroundColor(SIDEBAR)
        Children [ @launcher_label_with_font(font, label, 16.0) ]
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
