use std::time::Duration;

use bevy::{
    camera::{RenderTarget, visibility::VisibilitySystems},
    prelude::*,
    ui::{CalculatedClip, ComputedUiTargetCamera, UiGlobalTransform, UiSystems},
    window::{PrimaryWindow, WindowRef},
};

use super::UI_MOTION_INTERVAL;

pub(super) struct CursorMotionPlugin;

impl Plugin for CursorMotionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CursorMotion>().add_systems(
            PostUpdate,
            update_cursor
                .after(UiSystems::PostLayout)
                .after(VisibilitySystems::VisibilityPropagate),
        );
    }
}

#[derive(Resource, Default)]
pub(super) struct CursorMotion(Option<Movement>);

impl CursorMotion {
    pub(super) fn slide_to(&mut self, target: Entity) {
        self.0 = Some(Movement::Slide(Slide {
            target,
            start: None,
        }));
    }

    pub(super) fn recenter(&mut self) {
        self.0 = Some(Movement::Center);
    }
}

enum Movement {
    Slide(Slide),
    Center,
}

struct Slide {
    target: Entity,
    start: Option<(Vec2, Duration)>,
}

fn update_cursor(
    mut motion: ResMut<CursorMotion>,
    time: Res<Time<Real>>,
    window: Single<(Entity, &mut Window), With<PrimaryWindow>>,
    nodes: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        &ComputedUiTargetCamera,
        &InheritedVisibility,
        Option<&CalculatedClip>,
    )>,
    cameras: Query<(&Camera, &RenderTarget)>,
) {
    if motion.0.is_none() {
        return;
    }
    let (window_entity, mut window) = window.into_inner();
    let movement = motion.0.take().expect("pending cursor movement");
    let size = window.physical_size().as_vec2();
    if !window.focused || size.x == 0.0 || size.y == 0.0 {
        return;
    }

    let position = match movement {
        Movement::Center => size * 0.5,
        Movement::Slide(mut slide) => {
            let Ok((node, transform, target_camera, visibility, clip)) = nodes.get(slide.target)
            else {
                return;
            };
            if !visibility.get() || node.size().min_element() <= 0.0 {
                return;
            }
            let local_center = transform.translation;
            if clip.is_some_and(|clip| !clip.contains_point(local_center)) {
                return;
            }
            let Some((camera, render_target)) = target_camera
                .get()
                .and_then(|entity| cameras.get(entity).ok())
            else {
                return;
            };
            let primary_target = RenderTarget::Window(WindowRef::Primary);
            if !camera.is_active
                || render_target.normalize(Some(window_entity))
                    != primary_target.normalize(Some(window_entity))
            {
                return;
            }
            let Some(viewport) = camera.physical_viewport_rect() else {
                return;
            };
            let target = viewport.min.as_vec2() + local_center;
            if !local_center.cmpge(Vec2::ZERO).all()
                || !target.cmplt(viewport.max.as_vec2().min(size)).all()
            {
                return;
            }

            let (from, started_at) = *slide.start.get_or_insert_with(|| {
                (
                    window.physical_cursor_position().unwrap_or(target),
                    time.elapsed(),
                )
            });
            let elapsed = time.elapsed() - started_at;
            if elapsed >= UI_MOTION_INTERVAL || from == target {
                target
            } else {
                motion.0 = Some(Movement::Slide(slide));
                from.lerp(
                    target,
                    elapsed.as_secs_f32() / UI_MOTION_INTERVAL.as_secs_f32(),
                )
            }
        }
    };
    if window.physical_cursor_position() != Some(position) {
        window.set_physical_cursor_position(Some(position.as_dvec2()));
    }
}
