use bevy::{
    diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin},
    prelude::*,
    ui::widget::TextShadow,
};

use super::super::{local_game::LocalScreen, local_input::LocalCharacter};
use super::{LauncherFont, launcher_label_with_font, show_node};

pub(super) struct GameHudPlugin;

impl Plugin for GameHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FrameTimeDiagnosticsPlugin::default())
            .add_systems(OnEnter(LocalScreen::Game), spawn_hud)
            .add_systems(Update, update_hud.run_if(in_state(LocalScreen::Game)));
    }
}

#[derive(Clone, Component, Default)]
struct GameHud;

fn spawn_hud(mut commands: Commands, font: Res<LauncherFont>) {
    let font = font.0.clone();
    commands
        .spawn_scene(bsn! {
            @launcher_label_with_font(font, "", 14.0)
            GameHud
            Node { display: Display::None, position_type: PositionType::Absolute, top: px(8), left: px(8) }
            Visibility::Hidden
            Pickable::IGNORE
            TextShadow { offset: {Vec2::ONE}, color: Color::BLACK }
        })
        .insert(DespawnOnExit(LocalScreen::Game));
}

fn update_hud(
    diagnostics: Res<DiagnosticsStore>,
    character: Option<Single<&Transform, With<LocalCharacter>>>,
    hud: Single<(&mut Node, &mut Visibility, &mut Text), With<GameHud>>,
) {
    let (mut node, mut visibility, mut text) = hud.into_inner();
    show_node(&mut node, &mut visibility, character.is_some());
    let Some(character) = character else { return };
    let Vec3 { x, y, z } = character.translation;
    let fps = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FPS)
        .and_then(|sample| sample.smoothed());
    let value = match fps {
        Some(fps) => format!("{fps:.0} FPS\n({x:.2}, {y:.2}, {z:.2})"),
        None => format!("— FPS\n({x:.2}, {y:.2}, {z:.2})"),
    };
    if text.0 != value {
        text.0 = value;
    }
}
