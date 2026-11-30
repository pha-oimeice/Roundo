use bevy::{
    ecs::template::FromTemplate,
    feathers::{controls::FeathersTextInputContainer, theme::ThemeTextColor, tokens},
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    scene::Scene,
    ui_widgets::Activate,
};

use super::super::local_game::{LocalControl, LocalScreen};
use super::{
    BACKGROUND, DIVIDER, LauncherFont, MenuEmojiFont, SIDEBAR, content_header_divider_scene,
    cursor_motion::CursorMotion,
    launcher_label_with_font, menu_emoji_scene,
    menu_navigation::MenuBack,
    menu_rail::{self, RailSide},
    show_node,
};

mod profile;

const ICON_COLOR: Color = Color::srgb_u8(227, 234, 242);

pub(super) struct GameMenuPlugin;

impl Plugin for GameMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(LocalScreen::Game), spawn_game_menu)
            .add_systems(
                Update,
                (
                    back_from_game_menu,
                    sync_game_menu,
                    profile::sync_intent_bodies,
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
struct ProfileButton;

#[derive(Component, FromTemplate)]
struct PageButton(Entity);

#[derive(Clone, Component, Default)]
struct GameMenuPage;

fn spawn_game_menu(mut commands: Commands, font: Res<LauncherFont>, emoji: Res<MenuEmojiFont>) {
    let profile = profile::page_scene(font.0.clone());
    let inventory = inventory_page_scene(font.0.clone(), emoji.0.clone());
    let font = font.0.clone();
    let side = RailSide::Left;
    commands
        .spawn_scene(bsn! {
            @menu_rail::overlay_scene(side)
            GameMenu
            Children [
                // The rail stacks above the page so its hover labels stay visible.
                @menu_rail::rail_scene(side)
                ZIndex(1)
                Children [
                    @menu_rail::button_scene(side, font.clone(), "Profile", profile_icon_scene())
                    ProfileButton
                    PageButton(#ProfilePage)
                    on(open_page)
                    --
                    @menu_rail::button_scene(side, font, "Inventory", inventory_icon_scene())
                    PageButton(#InventoryPage)
                    on(open_page)
                ]
                --
                #ProfilePage
                @{profile}
                --
                #InventoryPage
                @{inventory}
            ]
        })
        .insert(DespawnOnExit(LocalScreen::Game));
}

fn profile_icon_scene() -> impl Scene {
    bsn! {
        Pickable::IGNORE
        Node { width: px(24), height: px(24), align_items: AlignItems::Center, justify_content: JustifyContent::Center, flex_direction: FlexDirection::Column, row_gap: px(2) }
        Children [
            Pickable::IGNORE
            Node { width: px(8), height: px(8), border_radius: {BorderRadius::all(percent(50))} }
            BackgroundColor(ICON_COLOR)
            --
            Pickable::IGNORE
            Node { width: px(17), height: px(10), border_radius: {BorderRadius::top(px(6))} }
            BackgroundColor(ICON_COLOR)
        ]
    }
}

fn inventory_icon_scene() -> impl Scene {
    bsn! {
        Pickable::IGNORE
        Node { width: px(24), height: px(24), align_items: AlignItems::Center, justify_content: JustifyContent::Center, flex_direction: FlexDirection::Column }
        Children [
            Pickable::IGNORE
            Node { width: px(10), height: px(5), border: {UiRect::all(px(2))}, border_radius: {BorderRadius::top(px(3))} }
            BorderColor::all(ICON_COLOR)
            --
            Pickable::IGNORE
            Node { width: px(20), height: px(13), border_radius: {BorderRadius::all(px(3))}, align_items: AlignItems::Center, justify_content: JustifyContent::Center }
            BackgroundColor(ICON_COLOR)
            Children [
                Pickable::IGNORE
                Node { width: px(5), height: px(3), border_radius: {BorderRadius::all(px(1))} }
                BackgroundColor(BACKGROUND)
            ]
        ]
    }
}

fn page_root_scene() -> impl Scene {
    bsn! {
        GameMenuPage
        Visibility::Hidden
        Node { display: Display::None, min_width: px(0), min_height: px(0) }
    }
}

fn inventory_page_scene(font: Handle<Font>, emoji: Handle<Font>) -> impl Scene {
    bsn! {
        @page_root_scene()
        Node { flex_grow: 1.0, margin: {UiRect::all(px(24))}, border: {UiRect::all(px(1))} }
        BackgroundColor(BACKGROUND)
        BorderColor::all(DIVIDER)
        Children [
            Node {
                width: percent(37), min_width: px(0), flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                padding: {UiRect::all(px(12))}, row_gap: px(10),
                border: {UiRect::right(px(1))}, overflow: {Overflow::clip()},
            }
            BorderColor::all(DIVIDER)
            Children [
                Node {
                    flex_direction: FlexDirection::Column, flex_grow: 1.0,
                    flex_basis: px(0), min_height: px(0), row_gap: px(8),
                }
                Children [
                    @launcher_label_with_font(font.clone(), "Inventory", 20.0)
                    --
                    @launcher_label_with_font(font.clone(), "Access rights are not connected yet.", 16.0)
                    ThemeTextColor(tokens::TEXT_DIM)
                    --
                    Node { flex_grow: 1.0 }
                    --
                    @search_placeholder_scene(font.clone(), emoji)
                ]
                --
                @content_header_divider_scene()
                --
                Node {
                    flex_direction: FlexDirection::Column, flex_grow: 1.0,
                    flex_basis: px(0), min_height: px(0), row_gap: px(8),
                }
                Children [
                    @launcher_label_with_font(font.clone(), "Information", 18.0)
                    --
                    @launcher_label_with_font(font, "No entry selected.", 16.0)
                    ThemeTextColor(tokens::TEXT_DIM)
                ]
            ]
            --
            Node {
                flex_grow: 1.0, min_width: px(0), flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart, padding: {UiRect::top(px(8))}, row_gap: px(4),
                overflow: {Overflow::clip()},
            }
            Children [
                @workspace_placeholder_scene()
                --
                @workspace_placeholder_scene()
            ]
        ]
    }
}

fn search_placeholder_scene(font: Handle<Font>, emoji: Handle<Font>) -> impl Scene {
    bsn! {
        @FeathersTextInputContainer
        Pickable::IGNORE
        Node {
            width: percent(100), max_width: px(264), height: px(36), flex_grow: 0.0, flex_shrink: 0.0,
            justify_content: JustifyContent::FlexStart, align_self: AlignSelf::FlexStart,
            padding: {UiRect::horizontal(px(8))}, column_gap: px(8),
        }
        Children [
            @menu_emoji_scene(emoji, "🔍", 16.0)
            --
            @launcher_label_with_font(font, "Search", 16.0)
            Pickable::IGNORE
            ThemeTextColor(tokens::TEXT_DIM)
        ]
    }
}

fn workspace_placeholder_scene() -> impl Scene {
    bsn! {
        Pickable::IGNORE
        Node {
            width: px(120), height: px(40), flex_shrink: 0.0,
            border: {UiRect::all(px(1))}, border_radius: {BorderRadius::right(px(8))},
        }
        BackgroundColor(SIDEBAR)
        BorderColor::all(DIVIDER)
    }
}

fn open_page(
    event: On<Activate>,
    control: Res<LocalControl>,
    buttons: Query<&PageButton>,
    mut menu: Single<&mut GameMenu>,
    mut pages: Query<(Entity, &mut Node, &mut Visibility), With<GameMenuPage>>,
) {
    if *control != LocalControl::GameMenu {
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
    if !back.0 || *control != LocalControl::GameMenu {
        return;
    }
    if let Some(open) = menu.open_page.take() {
        let (mut node, mut visibility) = pages.get_mut(open.page).expect("open game menu page");
        show_node(&mut node, &mut visibility, false);
        focus.set(open.opener, FocusCause::Auto);
    } else {
        *control = LocalControl::Playing;
    }
}

fn sync_game_menu(
    control: Res<LocalControl>,
    menu: Single<(&mut Node, &mut Visibility), With<GameMenu>>,
    profile: Single<Entity, With<ProfileButton>>,
    mut focus: ResMut<InputFocus>,
    mut cursor: ResMut<CursorMotion>,
) {
    let show = *control == LocalControl::GameMenu;
    let (mut node, mut visibility) = menu.into_inner();
    if show == (node.display != Display::None) {
        return;
    }
    show_node(&mut node, &mut visibility, show);
    if show {
        focus.set(*profile, FocusCause::Auto);
        cursor.slide_to(*profile);
    } else {
        focus.clear();
        cursor.recenter();
    }
}
