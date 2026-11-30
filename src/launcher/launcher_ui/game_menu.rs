use bevy::{
    ecs::template::EntityTemplate,
    feathers::{
        controls::FeathersTextInputContainer, focus::FocusIndicator, theme::ThemeTextColor, tokens,
    },
    input_focus::{FocusCause, InputFocus, tab_navigation::TabGroup},
    picking::cursor::EntityCursor,
    prelude::*,
    scene::Scene,
    ui_widgets::{ControlOrientation, SelectedTab, Tab, TabList},
    window::SystemCursorIcon,
};

use super::super::local_game::{LocalControl, LocalScreen};
use super::{
    BACKGROUND, DIVIDER, LauncherFont, LauncherTabBody, MENU_RAIL_WIDTH_PX, MenuEmojiFont, SIDEBAR,
    content_header_divider_scene, cursor_motion::CursorMotion, highlight::Highlight,
    launcher_frame_layout_scene, launcher_label_with_font, launcher_root_layout_scene,
    launcher_tab_list_scene, menu_emoji_scene, show_node,
};

const ICON_COLOR: Color = Color::srgb_u8(227, 234, 242);

pub(super) struct GameMenuPlugin;

impl Plugin for GameMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(LocalScreen::Game), spawn_game_menu)
            .add_systems(Update, sync_game_menu.run_if(in_state(LocalScreen::Game)));
    }
}

#[derive(Clone, Component, Default)]
struct GameMenu;

#[derive(Clone, Component, Default)]
struct GameMenuRail;

fn spawn_game_menu(mut commands: Commands, font: Res<LauncherFont>, emoji: Res<MenuEmojiFont>) {
    let profile = page_scene(
        font.0.clone(),
        emoji.0.clone(),
        "Profile",
        "Character information is not connected yet.",
    );
    let inventory = page_scene(
        font.0.clone(),
        emoji.0.clone(),
        "Inventory",
        "Access rights are not connected yet.",
    );
    commands
        .spawn_scene(bsn! {
            @launcher_root_layout_scene()
            GameMenu
            GlobalZIndex(2)
            TabGroup
            Visibility::Hidden
            Pickable::IGNORE
            Node { display: Display::None, position_type: PositionType::Absolute, top: px(0), left: px(0) }
            Children [
                @launcher_frame_layout_scene()
                Node { padding: UiRect::ZERO, column_gap: px(0), border: {UiRect::all(px(1))} }
                BackgroundColor(BACKGROUND)
                BorderColor::all(DIVIDER)
                Children [
                    @launcher_tab_list_scene(#ProfileTab)
                    GameMenuRail
                    TabList { orientation: ControlOrientation::Vertical }
                    Node {
                        width: px(MENU_RAIL_WIDTH_PX), flex_shrink: 0.0,
                        flex_direction: FlexDirection::Column, row_gap: px(12),
                        align_items: AlignItems::Center, padding: {UiRect::vertical(px(12))},
                        border: {UiRect::right(px(1))},
                    }
                    BackgroundColor(SIDEBAR)
                    BorderColor::all(DIVIDER)
                    Children [
                        #ProfileTab
                        @menu_tab_scene("Profile", #ProfilePage, profile_icon_scene())
                        --
                        @menu_tab_scene("Inventory", #InventoryPage, inventory_icon_scene())
                    ]
                    --
                    #ProfilePage
                    @{profile}
                    --
                    #InventoryPage
                    @{inventory}
                    Node { display: Display::None }
                    Visibility::Hidden
                ]
            ]
        })
        .insert(DespawnOnExit(LocalScreen::Game));
}

fn menu_tab_scene(title: &'static str, page: EntityTemplate, icon: impl Scene) -> impl Scene {
    bsn! {
        Tab
        LauncherTabBody(page)
        AccessibleLabel(title)
        FocusIndicator
        Highlight { idle: BACKGROUND }
        EntityCursor::System(SystemCursorIcon::Pointer)
        Node {
            width: px(54), height: px(54), flex_shrink: 0.0,
            align_items: AlignItems::Center, justify_content: JustifyContent::Center,
            border: {UiRect::all(px(1))}, border_radius: {BorderRadius::all(percent(50))},
        }
        BorderColor::all(DIVIDER)
        Children [ @{icon} ]
    }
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

fn page_scene(
    font: Handle<Font>,
    emoji: Handle<Font>,
    title: &'static str,
    empty: &'static str,
) -> impl Scene {
    bsn! {
        Node { flex_grow: 1.0, min_width: px(0), min_height: px(0) }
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
                    @launcher_label_with_font(font.clone(), title, 20.0)
                    --
                    @launcher_label_with_font(font.clone(), empty, 16.0)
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

fn sync_game_menu(
    control: Res<LocalControl>,
    menu: Single<(&mut Node, &mut Visibility), With<GameMenu>>,
    rail: Single<&SelectedTab, With<GameMenuRail>>,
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
        let selected = rail.0.expect("game menu has a selected tab");
        focus.set(selected, FocusCause::Auto);
        cursor.slide_to(selected);
    } else if *control == LocalControl::Playing {
        focus.clear();
        cursor.recenter();
    }
}
