use std::time::Duration;

use bevy::{
    prelude::*,
    ui::{FocusPolicy, LayoutConfig, UiScale},
    window::{CursorOptions, PrimaryWindow, WindowEvent},
};

const TRAIL_LIFETIME: Duration = Duration::from_millis(500);
const MIN_DISPLACEMENT: f32 = 50.0;
const MAX_DISPLACEMENT: f32 = 550.0;
const TRAIL_WIDTH: f32 = 2.0;

pub(super) struct CursorTrailPlugin;

impl Plugin for CursorTrailPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostStartup, spawn_trail_layer)
            .add_systems(Update, update_trail);
    }
}

#[derive(Component)]
struct TrailLayer;

#[derive(Component)]
struct TrailSegment {
    expires_at: Duration,
}

#[derive(Default)]
struct TrailSampling {
    visible: bool,
    previous: Option<Vec2>,
}

fn spawn_trail_layer(mut commands: Commands) {
    commands.spawn((
        TrailLayer,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..Default::default()
        },
        LayoutConfig {
            use_rounding: false,
        },
        GlobalZIndex(i32::MAX),
        FocusPolicy::Pass,
        Pickable::IGNORE,
    ));
}

fn update_trail(
    mut events: MessageReader<WindowEvent>,
    mut sampling: Local<TrailSampling>,
    time: Res<Time<Real>>,
    ui_scale: Res<UiScale>,
    window: Single<(Entity, &Window, &CursorOptions), With<PrimaryWindow>>,
    layer: Single<Entity, With<TrailLayer>>,
    segments: Query<(Entity, &TrailSegment)>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    for (entity, segment) in &segments {
        if now >= segment.expires_at {
            commands.entity(entity).despawn();
        }
    }

    let (window_entity, window, cursor) = *window;
    if !cursor.visible {
        *sampling = TrailSampling::default();
        events.clear();
        return;
    }
    if !sampling.visible {
        sampling.visible = true;
        sampling.previous = window.cursor_position();
        // The queued movement predates the visibility transition.
        events.clear();
        return;
    }

    let window_size = Vec2::new(window.width(), window.height());
    for event in events.read() {
        match event {
            WindowEvent::CursorLeft(event) if event.window == window_entity => {
                sampling.previous = None;
            }
            WindowEvent::WindowFocused(event) if event.window == window_entity => {
                sampling.previous = None;
            }
            WindowEvent::WindowScaleFactorChanged(event) if event.window == window_entity => {
                sampling.previous = None;
            }
            WindowEvent::CursorMoved(event) if event.window == window_entity => {
                let to = event.position;
                if !to.cmpge(Vec2::ZERO).all() || !to.cmplt(window_size).all() {
                    sampling.previous = None;
                    continue;
                }
                let Some(from) = sampling.previous.replace(to) else {
                    continue;
                };
                let delta = to - from;
                let displacement = delta.abs().element_sum();
                let brightness = ((displacement - MIN_DISPLACEMENT)
                    / (MAX_DISPLACEMENT - MIN_DISPLACEMENT))
                    .clamp(0.0, 1.0);
                if brightness == 0.0 {
                    continue;
                }

                // Cursor positions are window-logical pixels; Node::Px also includes UiScale.
                let center = (from + to) * 0.5 / ui_scale.0;
                let length = delta.length() / ui_scale.0;
                commands.spawn((
                    TrailSegment {
                        expires_at: now + TRAIL_LIFETIME,
                    },
                    ChildOf(*layer),
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(center.x - length * 0.5),
                        top: px(center.y - TRAIL_WIDTH * 0.5),
                        width: px(length),
                        height: px(TRAIL_WIDTH),
                        ..Default::default()
                    },
                    UiTransform::from_rotation(Rot2::radians(delta.to_angle())),
                    BackgroundColor(Color::WHITE.with_alpha(brightness)),
                    FocusPolicy::Pass,
                    Pickable::IGNORE,
                ));
            }
            _ => {}
        }
    }
}
