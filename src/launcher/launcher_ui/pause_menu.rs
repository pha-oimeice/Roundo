use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    ui_widgets::Activate,
};

use super::super::local_game::{LocalControl, LocalScreen};
use super::{
    LauncherFont, MenuEmojiFont, OPTION_TITLE, OptionWindow, close_option_window,
    cursor_motion::CursorMotion,
    local_saves::return_to_launcher,
    menu_emoji_scene, menu_icons,
    menu_navigation::MenuBack,
    menu_rail::{self, RailSide},
    open_option_window, show_node,
};

pub(super) struct PauseMenuPlugin;

impl Plugin for PauseMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(LocalScreen::Game), spawn_pause_menu)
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

fn spawn_pause_menu(
    mut commands: Commands,
    font: Res<LauncherFont>,
    emoji_font: Res<MenuEmojiFont>,
) {
    let font = font.0.clone();
    let emoji_font = emoji_font.0.clone();
    let side = RailSide::Right;
    commands
        .spawn_scene(bsn! {
            @menu_rail::overlay_scene(side)
            PauseMenu
            Children [
                @menu_rail::rail_scene(side)
                Children [
                    @menu_rail::button_scene(side, font.clone(), "Resume", menu_emoji_scene(emoji_font.clone(), menu_icons::PLAY, 27.0))
                    ResumeButton
                    on(resume_game)
                    --
                    @menu_rail::button_scene(side, font.clone(), OPTION_TITLE, menu_emoji_scene(emoji_font.clone(), menu_icons::OPTION, 27.0))
                    OptionButton
                    on(open_option_window)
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
    resume: Single<Entity, With<ResumeButton>>,
    mut focus: ResMut<InputFocus>,
    mut cursor: ResMut<CursorMotion>,
) {
    if !control.is_changed() {
        return;
    }
    let (mut node, mut visibility) = menu.into_inner();
    match *control {
        LocalControl::Loading => {}
        LocalControl::PauseMenu => {
            show_node(&mut node, &mut visibility, true);
            focus.set(*resume, FocusCause::Auto);
            cursor.slide_to(*resume);
        }
        LocalControl::Playing
        | LocalControl::GameMenu { .. }
        | LocalControl::Inventory
        | LocalControl::ItemSpace { .. } => {
            if node.display != Display::None {
                show_node(&mut node, &mut visibility, false);
                close_option_window(option);
                focus.clear();
            }
        }
    }
}

fn resume_game(
    _: On<Activate>,
    mut control: ResMut<LocalControl>,
    mut focus: ResMut<InputFocus>,
    mut cursor: ResMut<CursorMotion>,
) {
    if *control == LocalControl::PauseMenu {
        cursor.recenter();
        *control = LocalControl::Playing;
        focus.clear();
    }
}

fn back_from_pause_menu(
    control: Res<LocalControl>,
    back: Res<MenuBack>,
    option: Single<(&mut Node, &mut Visibility), With<OptionWindow>>,
    option_button: Single<Entity, With<OptionButton>>,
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
    } else {
        commands.trigger(Activate { entity: *resume });
    }
}
