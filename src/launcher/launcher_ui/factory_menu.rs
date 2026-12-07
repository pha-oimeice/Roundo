use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    ui_widgets::{Activate, ScrollArea},
};

use super::super::local_game::{FactoryManagerMode, LocalControl, LocalScreen, exit_item_space};
use super::{
    BACKGROUND, LauncherFont, MenuEmojiFont,
    cursor_motion::CursorMotion,
    launcher_label_with_font, menu_emoji_scene, menu_icons,
    menu_navigation::MenuBack,
    menu_rail::{self, RailSide},
    reveal_focused_tab, show_node,
};

pub(super) struct FactoryMenuPlugin;

impl Plugin for FactoryMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(LocalScreen::Game), spawn_factory_menu)
            .add_systems(
                Update,
                sync_factory_menu.run_if(in_state(LocalScreen::Game)),
            );
    }
}

#[derive(Clone, Component, Default)]
struct FactoryMenu;

#[derive(Clone, Component, Default)]
struct ExitButton;

#[derive(Clone, Component, Default)]
struct ExitList;

#[derive(Clone, Component, Default)]
struct ExitFailure;

type ExitListNode = (
    Entity,
    &'static mut Node,
    &'static mut Visibility,
    &'static mut ScrollPosition,
);

fn spawn_factory_menu(mut commands: Commands, font: Res<LauncherFont>, emoji: Res<MenuEmojiFont>) {
    let font = font.0.clone();
    let emoji = emoji.0.clone();
    let side = RailSide::Left;
    let list_left = px(menu_rail::WIDTH_PX + menu_rail::GAP_PX);
    commands.spawn_scene(bsn! {
        @menu_rail::overlay_scene(side)
        FactoryMenu
        Children [
            @menu_rail::rail_scene(side)
            Node { justify_content: JustifyContent::FlexEnd }
            ZIndex(1)
            Children [
                @menu_rail::button_scene(side, font.clone(), "Exit Space", menu_emoji_scene(emoji, menu_icons::QUIT, 27.0))
                ExitButton
                on(toggle_exit_list)
            ]
            --
            @menu_rail::rail_scene(side)
            ExitList
            ScrollArea
            Visibility::Hidden
            Node {
                display: Display::None, position_type: PositionType::Absolute,
                left: list_left, bottom: px(0), max_height: percent(100.0 / 3.0),
                overflow: {Overflow { x: OverflowAxis::Clip, ..Overflow::scroll_y() }},
            }
            --
            @launcher_label_with_font(font, "", 16.0)
            ExitFailure
            Visibility::Hidden
            Node {
                position_type: PositionType::Absolute,
                right: px(menu_rail::GAP_PX), bottom: px(menu_rail::GAP_PX),
                padding: {UiRect::axes(px(10), px(5))}, border_radius: {BorderRadius::all(px(6))},
            }
            BackgroundColor(BACKGROUND)
            Pickable::IGNORE
        ]
    }).insert(DespawnOnExit(LocalScreen::Game));
}

fn sync_factory_menu(
    mut control: ResMut<LocalControl>,
    back: Res<MenuBack>,
    menu: Single<
        (Entity, &mut Node, &mut Visibility),
        (With<FactoryMenu>, Without<ExitList>, Without<ExitFailure>),
    >,
    list: Single<ExitListNode, (With<ExitList>, Without<ExitFailure>)>,
    mut failure: Single<&mut Visibility, With<ExitFailure>>,
    button: Single<Entity, With<ExitButton>>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
    mut cursor: ResMut<CursorMotion>,
    mut commands: Commands,
) {
    let (root, mut menu, mut menu_visibility) = menu.into_inner();
    let mut list = list.into_inner();
    if *control == LocalControl::FactoryMenu && back.0 {
        if list.1.display != Display::None {
            close_exit_list(&mut commands, &mut list, &mut failure);
            focus.set(*button, FocusCause::Auto);
        } else {
            *control = LocalControl::FactoryManager;
        }
    }
    let show = *control == LocalControl::FactoryMenu;
    if show == (menu.display != Display::None) {
        return;
    }
    show_node(&mut menu, &mut menu_visibility, show);
    if show {
        focus.set(*button, FocusCause::Auto);
        cursor.slide_to(*button);
    } else {
        if focus
            .get()
            .is_some_and(|entity| parents.iter_ancestors(entity).any(|parent| parent == root))
        {
            focus.clear();
        }
        if list.1.display != Display::None {
            close_exit_list(&mut commands, &mut list, &mut failure);
        }
        if matches!(
            *control,
            LocalControl::FactoryManager | LocalControl::Playing
        ) {
            cursor.recenter();
        }
    }
}

fn close_exit_list(
    commands: &mut Commands,
    (entity, node, visibility, scroll): &mut (
        Entity,
        Mut<Node>,
        Mut<Visibility>,
        Mut<ScrollPosition>,
    ),
    failure: &mut Visibility,
) {
    show_node(node, visibility, false);
    **scroll = ScrollPosition::default();
    *failure = Visibility::Hidden;
    commands.entity(*entity).despawn_related::<Children>();
}

fn toggle_exit_list(
    _: On<Activate>,
    control: Res<LocalControl>,
    mode: Option<Res<FactoryManagerMode>>,
    list: Single<ExitListNode, (With<ExitList>, Without<ExitFailure>)>,
    failure: Single<(Entity, &mut Visibility), With<ExitFailure>>,
    font: Res<LauncherFont>,
    emoji: Res<MenuEmojiFont>,
    mut commands: Commands,
) {
    if *control != LocalControl::FactoryMenu {
        return;
    }
    let mode = mode.expect("the factory menu has a live visit path");
    let mut list = list.into_inner();
    let (notice, mut failure) = failure.into_inner();
    if list.1.display != Display::None {
        close_exit_list(&mut commands, &mut list, &mut failure);
        return;
    }
    let (parent, node, visibility, _) = &mut list;
    let parent = *parent;
    show_node(node, visibility, true);
    for (destination, item) in mode.exit_destinations() {
        let (label, icon) = match item {
            Some((depth, item)) => (
                format!("Level {depth} · Item {}", item.as_u128()),
                menu_icons::SPACE,
            ),
            None => ("Reality".to_owned(), menu_icons::LAUNCHER),
        };
        let button = menu_rail::button_scene(
            RailSide::Left,
            font.0.clone(),
            label,
            menu_emoji_scene(emoji.0.clone(), icon, 27.0),
        );
        commands
            .spawn_scene(bsn! {
                @{button}
                on(reveal_focused_tab)
                on(move |event: On<Activate>, mut commands: Commands| {
                    let row = event.entity;
                    commands.queue(move |world: &mut World| {
                        if !world.entities().contains(row)
                            || world.get::<Node>(parent).is_none_or(|node| node.display == Display::None)
                        {
                            return;
                        }
                        if let Err(message) = exit_item_space(world, destination) {
                            warn!("Cannot exit item space: {message}");
                            if let Ok(mut notice) = world.get_entity_mut(notice) {
                                notice.insert((Text::new(message), Visibility::Inherited));
                            }
                        }
                    });
                })
            })
            .insert(ChildOf(parent));
    }
}
