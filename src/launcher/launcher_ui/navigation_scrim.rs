use bevy::{
    ecs::template::FromTemplate,
    picking::hover::Hovered,
    prelude::*,
    render::{
        Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems,
        render_phase::ViewSortedRenderPhases,
        render_resource::{CachedPipelineState, PipelineCache},
        sync_world::MainEntity,
    },
    scene::Scene,
    shader::ShaderCacheError,
    ui::{BackgroundGradient, ColorStop, ComputedStackIndex, LinearGradient},
    ui_render::{TransparentUi, stack_z_offsets},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::{LauncherNavigationButton, LocalScreen, launcher_label_with_font};

pub(super) struct NavigationScrimPlugin;

#[derive(Clone, Default, Resource)]
struct ScrimReady(Arc<AtomicBool>);

#[derive(Default, Resource)]
struct ScrimRenderItem(Option<(MainEntity, f32)>);

#[derive(Component, FromTemplate)]
struct NavigationScrim(Entity);

impl Plugin for NavigationScrimPlugin {
    fn build(&self, app: &mut App) {
        let ready = ScrimReady::default();
        app.insert_resource(ready.clone())
            .add_systems(Update, sync_label.run_if(in_state(LocalScreen::Launcher)));
        app.sub_app_mut(RenderApp)
            .insert_resource(ready)
            .init_resource::<ScrimRenderItem>()
            .add_systems(RenderStartup, reset_warmup)
            .add_systems(ExtractSchedule, extract_scrim)
            .add_systems(
                Render,
                report_ready
                    .after(RenderSystems::Queue)
                    .before(RenderSystems::Render),
            );
    }
}

fn reset_warmup(ready: Res<ScrimReady>) {
    ready.0.store(false, Ordering::Relaxed);
}

fn extract_scrim(
    scrim: Extract<Query<(Entity, &ComputedStackIndex), With<NavigationScrim>>>,
    mut render_item: ResMut<ScrimRenderItem>,
    ready: Res<ScrimReady>,
) {
    if !ready.0.load(Ordering::Relaxed) {
        render_item.0 = scrim
            .single()
            .ok()
            .map(|(entity, stack)| (entity.into(), stack.0 as f32 + stack_z_offsets::GRADIENT));
    }
}

fn report_ready(
    scrim: Res<ScrimRenderItem>,
    phases: Res<ViewSortedRenderPhases<TransparentUi>>,
    cache: Res<PipelineCache>,
    ready: Res<ScrimReady>,
) {
    if ready.0.load(Ordering::Relaxed) {
        return;
    }
    let Some((entity, sort_key)) = scrim.0 else {
        return;
    };
    // Use the pipeline queued for the real scrim and its actual camera target.
    let Some(item) = phases
        .values()
        .flat_map(|phase| phase.items.values())
        .find(|item| item.entity.1 == entity && item.sort_key.0 == sort_key)
    else {
        return;
    };
    match cache.get_render_pipeline_state(item.pipeline) {
        CachedPipelineState::Ok(_) => ready.0.store(true, Ordering::Relaxed),
        CachedPipelineState::Queued
        | CachedPipelineState::Creating(_)
        | CachedPipelineState::Err(
            ShaderCacheError::ShaderNotLoaded(_) | ShaderCacheError::ShaderImportNotYetAvailable,
        ) => {}
        CachedPipelineState::Err(error) => {
            panic!("launcher navigation scrim shader failed: {error}")
        }
    }
}

fn gradient(black: Color) -> BackgroundGradient {
    LinearGradient::to_right(vec![
        ColorStop::percent(Color::NONE, 0),
        ColorStop::percent(black, 30),
        ColorStop::percent(black, 70),
        ColorStop::percent(Color::NONE, 100),
    ])
    .into()
}

pub(super) fn scene(font: Handle<Font>) -> impl Scene {
    // A visible node with transparent stops is extracted and queued before hover.
    let transparent = gradient(Color::NONE);
    bsn! {
        NavigationScrim(#FunctionName)
        Node {
            width: percent(100), justify_content: JustifyContent::Center,
            align_items: AlignItems::Center, padding: {UiRect::vertical(px(4))},
        }
        transparent
        Pickable::IGNORE
        Children [
            #FunctionName
            @launcher_label_with_font(font, "", 16.0)
            TextLayout::no_wrap()
            Pickable::IGNORE
        ]
    }
}

fn sync_label(
    ready: Res<ScrimReady>,
    mut warmed: Local<bool>,
    buttons: Query<(&Hovered, &AccessibleLabel), With<LauncherNavigationButton>>,
    scrim: Single<(&NavigationScrim, &mut BackgroundGradient, &mut Visibility)>,
    mut texts: Query<&mut Text>,
) {
    let (scrim, mut background, mut visibility) = scrim.into_inner();
    let ready = ready.0.load(Ordering::Relaxed);
    if ready != *warmed {
        *warmed = ready;
        *background = gradient(if ready {
            Color::srgba(0.0, 0.0, 0.0, 0.55)
        } else {
            Color::NONE
        });
        if !ready {
            texts
                .get_mut(scrim.0)
                .expect("launcher navigation label text")
                .0
                .clear();
            *visibility = Visibility::Inherited;
        }
    }
    if !ready {
        return;
    }
    if let Some((_, title)) = buttons.iter().find(|(hovered, _)| hovered.get()) {
        let mut text = texts
            .get_mut(scrim.0)
            .expect("launcher navigation label text");
        if text.0 != title.0 {
            text.0.clone_from(&title.0);
        }
        visibility.set_if_neq(Visibility::Inherited);
    } else {
        visibility.set_if_neq(Visibility::Hidden);
    }
}
