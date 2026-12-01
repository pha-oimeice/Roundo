use bevy::{
    ecs::template::FromTemplate,
    feathers::{theme::ThemeTextColor, tokens},
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    scene::{Scene, SceneList},
    ui_widgets::Activate,
};

use super::super::local_game::{LocalControl, LocalPlayer, LocalScreen, start_local_player};
use super::{
    BACKGROUND, LauncherFont, MenuEmojiFont, content_header_divider_scene,
    cursor_motion::CursorMotion,
    launcher_label_with_font, launcher_scroll_area_scene, menu_emoji_scene,
    menu_navigation::MenuBack,
    menu_rail::{self, RailSide},
    show_node,
};

mod avatar;

const INTENT_BODY: &str = "Intent Body";
const EXECUTION_BODY: &str = "Execution Body";
const RECORD_BODY: &str = "Record Body";

pub(super) struct GameMenuPlugin;

impl Plugin for GameMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(LocalScreen::Game), spawn_game_menu.after(start_local_player))
            .add_systems(
                Update,
                (
                    back_from_game_menu,
                    sync_game_menu,
                    avatar::sync_intent_bodies,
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
    player: Res<LocalPlayer>,
) {
    let font = font.0.clone();
    let emoji_font = emoji_font.0.clone();
    let player_name = player.name.clone();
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
                    @menu_rail::button_scene(side, font.clone(), "Avatar", menu_emoji_scene(emoji_font.clone(), "🎩", 27.0))
                    AvatarButton
                    PageButton(#AvatarPage)
                    on(open_page)
                    --
                    @menu_rail::button_scene(side, font.clone(), INTENT_BODY, menu_emoji_scene(emoji_font.clone(), "🧠", 27.0))
                    PageButton(#IntentBodyPage)
                    on(open_page)
                    --
                    @menu_rail::button_scene(side, font.clone(), EXECUTION_BODY, menu_emoji_scene(emoji_font.clone(), "❤", 27.0))
                    PageButton(#ExecutionBodyPage)
                    on(open_page)
                    --
                    @menu_rail::button_scene(side, font.clone(), RECORD_BODY, menu_emoji_scene(emoji_font, "📕", 27.0))
                    PageButton(#RecordBodyPage)
                    on(open_page)
                ]
                --
                #AvatarPage
                @avatar::page_scene(font.clone(), player_name)
                --
                #IntentBodyPage
                @placeholder_page_scene(font.clone(), INTENT_BODY)
                --
                #ExecutionBodyPage
                @placeholder_page_scene(font.clone(), EXECUTION_BODY)
                --
                #RecordBodyPage
                @placeholder_page_scene(font, RECORD_BODY)
            ]
        })
        .insert(DespawnOnExit(LocalScreen::Game));
}

fn body_panel_scene(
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
            @launcher_scroll_area_scene(contents)
        ]
    }
}

fn placeholder_page_scene(font: Handle<Font>, title: &'static str) -> impl Scene {
    body_panel_scene(
        font.clone(),
        title,
        bsn_list! {
            @launcher_label_with_font(font, "Management is not available yet.", 16.0)
            ThemeTextColor(tokens::TEXT_DIM)
            Pickable::IGNORE
        },
    )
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
    avatar: Single<Entity, With<AvatarButton>>,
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
        focus.set(*avatar, FocusCause::Auto);
        cursor.slide_to(*avatar);
    } else {
        focus.clear();
        cursor.recenter();
    }
}
