use bevy::{
    diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin},
    prelude::*,
    ui::widget::TextShadow,
};
use roundo_rendering::{ColliderDebug, LocalCreatureDebugVisual, SkeletonDebug};

use super::super::{local_game::LocalScreen, local_input::LocalCharacter};
use super::{LauncherFont, launcher_label_with_font, show_node};

pub(super) struct GameDebugPlugin;

impl Plugin for GameDebugPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FrameTimeDiagnosticsPlugin::default())
            .add_systems(OnEnter(LocalScreen::Game), spawn_debug_overlay)
            .add_systems(OnExit(LocalScreen::Game), hide_collider_debug)
            .add_systems(
                Update,
                update_debug_overlay.run_if(in_state(LocalScreen::Game)),
            );
    }
}

#[derive(Clone, Component, Default)]
pub(super) struct DebugOverlay {
    pub(super) enabled: bool,
}

fn spawn_debug_overlay(mut commands: Commands, font: Res<LauncherFont>) {
    let font = font.0.clone();
    commands
        .spawn_scene(bsn! {
            @launcher_label_with_font(font, "", 14.0)
            DebugOverlay
            Node { display: Display::None, position_type: PositionType::Absolute, top: px(8), left: px(8) }
            Visibility::Hidden
            Pickable::IGNORE
            TextShadow { offset: {Vec2::ONE}, color: Color::BLACK }
        })
        .insert(DespawnOnExit(LocalScreen::Game));
}

fn hide_collider_debug(mut colliders: ResMut<ColliderDebug>) {
    colliders.enabled = false;
}

fn update_debug_overlay(
    diagnostics: Res<DiagnosticsStore>,
    mut colliders: ResMut<ColliderDebug>,
    character: Option<
        Single<(Entity, &Transform, &mut LocalCreatureDebugVisual), With<LocalCharacter>>,
    >,
    overlay: Single<(&DebugOverlay, &mut Node, &mut Visibility, &mut Text)>,
    mut skeletons: Query<(&ChildOf, &mut SkeletonDebug)>,
) {
    let (overlay, mut node, mut visibility, mut text) = overlay.into_inner();
    if colliders.enabled != overlay.enabled {
        colliders.enabled = overlay.enabled;
    }
    show_node(
        &mut node,
        &mut visibility,
        overlay.enabled && character.is_some(),
    );
    let Some(character) = character else { return };
    let (entity, pose, mut visual) = character.into_inner();
    if visual.enabled != overlay.enabled {
        visual.enabled = overlay.enabled;
    }
    for (owner, mut skeleton) in &mut skeletons {
        if owner.parent() == entity && skeleton.enabled != overlay.enabled {
            skeleton.enabled = overlay.enabled;
        }
    }
    if !overlay.enabled {
        return;
    }
    let Vec3 { x, y, z } = pose.translation;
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
