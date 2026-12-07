use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    ui_widgets::Activate,
};

use super::super::local_game::{FactoryManagerMode, LocalControl, LocalScreen};
use super::{
    LauncherFont, MenuEmojiFont, OPTION_TITLE, OptionWindow, close_option_window,
    cursor_motion::CursorMotion,
    local_saves::return_to_launcher,
    menu_emoji_scene, menu_icons,
    menu_navigation::MenuBack,
    menu_rail::{self, RailSide},
    open_option_window, show_node,
};

mod manual;
pub(super) use manual::ManualPage;

pub(super) struct PauseMenuPlugin;

impl Plugin for PauseMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(manual::ManualPlugin)
            .add_systems(OnEnter(LocalScreen::Game), spawn_pause_menu)
            .add_systems(
                Update,
                (back_from_pause_menu, sync_pause_menu)
                    .chain()
                    .run_if(in_state(LocalScreen::Game)),
            );
    }
}

#[derive(Clone, Component, Default)]
struct PauseMenu;

#[derive(Clone, Component, Default)]
struct ResumeButton;

#[derive(Clone, Component, Default)]
struct OptionButton;

#[derive(Clone, Component, Default)]
struct ManualButton;

fn spawn_pause_menu(
    mut commands: Commands,
    font: Res<LauncherFont>,
    emoji_font: Res<MenuEmojiFont>,
    manual_library: Res<manual::ManualLibrary>,
) {
    let font = font.0.clone();
    let emoji_font = emoji_font.0.clone();
    let side = RailSide::Right;
    let manual = manual::page_scene(&manual_library, font.clone(), emoji_font.clone());
    commands
        .spawn_scene(bsn! {
            @menu_rail::overlay_scene(side)
            PauseMenu
            Children [
                @{manual}
                --
                @menu_rail::rail_scene(side)
                ZIndex(1)
                Children [
                    @menu_rail::button_scene(side, font.clone(), "Resume", menu_emoji_scene(emoji_font.clone(), menu_icons::PLAY, 27.0))
                    ResumeButton
                    on(resume_game)
                    --
                    @menu_rail::button_scene(side, font.clone(), OPTION_TITLE, menu_emoji_scene(emoji_font.clone(), menu_icons::OPTION, 27.0))
                    OptionButton
                    on(open_option_window)
                    --
                    @menu_rail::button_scene(side, font.clone(), manual::TITLE, menu_emoji_scene(emoji_font.clone(), menu_icons::MANUAL, 27.0))
                    ManualButton
                    on(open_manual)
                    --
                    Node { flex_grow: 1.0 }
                    Pickable::IGNORE
                    --
                    @menu_rail::button_scene(side, font, "Quit", menu_emoji_scene(emoji_font, menu_icons::QUIT, 27.0))
                    on(return_to_launcher)
                ]
            ]
        })
        .insert(DespawnOnExit(LocalScreen::Game));
}

fn sync_pause_menu(
    control: Res<LocalControl>,
    menu: Single<(&mut Node, &mut Visibility), (With<PauseMenu>, Without<OptionWindow>)>,
    option: Single<(&mut Node, &mut Visibility), With<OptionWindow>>,
    mut manual: Single<
        (&mut Node, &mut Visibility),
        (With<ManualPage>, Without<PauseMenu>, Without<OptionWindow>),
    >,
    resume: Single<Entity, With<ResumeButton>>,
    mut focus: ResMut<InputFocus>,
    mut cursor: ResMut<CursorMotion>,
) {
    if !control.is_changed() {
        return;
    }
    let (mut node, mut visibility) = menu.into_inner();
    let show = *control == LocalControl::PauseMenu;
    if show == (node.display != Display::None) {
        return;
    }
    show_node(&mut node, &mut visibility, show);
    if show {
        focus.set(*resume, FocusCause::Auto);
        cursor.slide_to(*resume);
    } else {
        close_option_window(option);
        let (node, visibility) = &mut *manual;
        show_node(node, visibility, false);
        focus.clear();
    }
}

fn open_manual(
    _: On<Activate>,
    control: Res<LocalControl>,
    option: Single<(&mut Node, &mut Visibility), With<OptionWindow>>,
    mut manual: Single<(&mut Node, &mut Visibility), (With<ManualPage>, Without<OptionWindow>)>,
) {
    if *control == LocalControl::PauseMenu {
        close_option_window(option);
        let (node, visibility) = &mut *manual;
        show_node(node, visibility, true);
    }
}

fn resume_game(
    _: On<Activate>,
    mut control: ResMut<LocalControl>,
    factory: Option<Res<FactoryManagerMode>>,
    mut focus: ResMut<InputFocus>,
    mut cursor: ResMut<CursorMotion>,
) {
    if *control == LocalControl::PauseMenu {
        cursor.recenter();
        *control = if factory.is_some() {
            LocalControl::FactoryManager
        } else {
            LocalControl::Playing
        };
        focus.clear();
    }
}

fn back_from_pause_menu(
    control: Res<LocalControl>,
    back: Res<MenuBack>,
    option: Single<(&mut Node, &mut Visibility), With<OptionWindow>>,
    option_button: Single<Entity, With<OptionButton>>,
    mut manual: Single<(&mut Node, &mut Visibility), (With<ManualPage>, Without<OptionWindow>)>,
    manual_button: Single<Entity, With<ManualButton>>,
    resume: Single<Entity, With<ResumeButton>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if !back.0 || *control != LocalControl::PauseMenu {
        return;
    }
    if option.0.display != Display::None {
        close_option_window(option);
        focus.set(*option_button, FocusCause::Auto);
    } else if manual.0.display != Display::None {
        let (node, visibility) = &mut *manual;
        show_node(node, visibility, false);
        focus.set(*manual_button, FocusCause::Auto);
    } else {
        commands.trigger(Activate { entity: *resume });
    }
}
