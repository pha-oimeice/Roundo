//! Persistent graph viewport. Only the scroll container moves when panning;
//! wheel zoom is local to this container, not the launcher's other scroll areas.

mod rendering;

use super::{DevPage, LauncherFont, LauncherMenu, LocalScreen, View, label};
use crate::launcher::{
    attribute_library::AttributeLibrary,
    config_store::ClientConfigStore,
    launcher_ui::{BACKGROUND, DIVIDER, UI_MOTION_INTERVAL, list_button, list_label},
    local_input::Function,
};
use bevy::{
    feathers::controls::FeathersScrollbar,
    input::mouse::MouseScrollPixelsPerLine,
    input_focus::InputFocus,
    picking::events::{PointerDrag, PointerScroll},
    prelude::*,
    scene::Scene,
    ui::{ComputedUiRenderTargetInfo, LayoutConfig, UiGlobalTransform, UiScale},
    ui_widgets::{Activate, ControlOrientation},
};
use roundo_infrastructure::{
    dsa::data_structure::graph::dag::{Dag, layout::Layout},
    user_config::GraphViewConfig,
};
use std::{collections::BTreeMap, sync::Arc};

type Name = &'static str;

#[derive(Component, Clone, Default)]
pub(super) struct Canvas;
#[derive(Component, Clone, Default)]
pub(super) struct Magnification;

#[derive(Component, Clone, Default)]
pub(super) struct Viewport {
    target: Option<f32>,
    anchor: Option<Vec2>,
    fit: bool,
}

#[derive(Component, Clone, Copy)]
enum Zoom {
    In,
    Out,
    Fit,
}

pub(in crate::launcher::launcher_ui) fn scene(font: Handle<Font>) -> impl Scene {
    bsn! {
        Node {
            flex_direction: FlexDirection::Column, flex_grow: 1.0, flex_basis: px(0), min_width: px(0), min_height: px(0),
            border: {UiRect::all(px(1))}, border_radius: {BorderRadius::all(px(8))}, overflow: {Overflow::clip()},
        }
        BackgroundColor(BACKGROUND)
        BorderColor::all(DIVIDER)
        Children [
            Node { flex_grow: 1.0, min_height: px(0), flex_basis: px(0) }
            Children [
                #Viewport
                Viewport
                ScrollPosition
                LayoutConfig { use_rounding: false }
                Node { flex_basis: px(0), flex_grow: 1.0, min_width: px(0), min_height: px(0), overflow: {Overflow::scroll()} }
                on(zoom_wheel)
                on(pan)
                Children [
                    Canvas
                    Pickable::IGNORE
                    Node { flex_shrink: 0.0, overflow: {Overflow::clip()} }
                ]
                --
                @FeathersScrollbar { @target: #Viewport, @orientation: ControlOrientation::Vertical }
                Node { width: px(8), flex_shrink: 0.0 }
            ]
            --
            @FeathersScrollbar { @target: #Viewport, @orientation: ControlOrientation::Horizontal }
            Node { height: px(8), flex_shrink: 0.0, margin: {UiRect::right(px(8))} }
            --
            Node { align_items: AlignItems::Center, justify_content: JustifyContent::FlexEnd, flex_wrap: FlexWrap::Wrap, column_gap: px(8), padding: {UiRect::all(px(8))} }
            Children [
                @control(font.clone(), "−", Zoom::Out)
                --
                @label(font.clone(), "") Magnification
                --
                @control(font.clone(), "+", Zoom::In)
                --
                @control(font, "Fit", Zoom::Fit)
            ]
        ]
    }
}

fn control(font: Handle<Font>, text: &'static str, zoom: Zoom) -> impl Scene {
    bsn! {
        @list_button(text)
        zoom
        Node { min_width: px(32), min_height: px(32), padding: {UiRect::horizontal(px(8))} }
        on(zoom_button)
        Children [ @list_label(font, text, 16.0) ]
    }
}

fn active(menu: &LauncherMenu, screen: &State<LocalScreen>) -> bool {
    *menu == LauncherMenu::Dev(DevPage::Attributes) && *screen.get() == LocalScreen::Launcher
}

fn clamp_zoom(zoom: f32, config: GraphViewConfig) -> f32 {
    zoom.clamp(
        f32::from(config.min_zoom_percent) / 100.,
        f32::from(config.max_zoom_percent) / 100.,
    )
}

impl Viewport {
    fn zoom(&mut self, steps: f32, anchor: Option<Vec2>, config: GraphViewConfig) {
        let Some(target) = self.target else { return };
        let step = 1. + f32::from(config.zoom_step_percent) / 100.;
        self.target = Some(clamp_zoom(target * step.powf(steps), config));
        self.anchor = anchor;
        self.fit = false;
    }
}

fn zoom_button(
    event: On<Activate>,
    buttons: Query<(&Zoom, &InheritedVisibility)>,
    mut viewport: Single<&mut Viewport>,
    config: Res<ClientConfigStore>,
    menu: Res<LauncherMenu>,
    screen: Res<State<LocalScreen>>,
) {
    let Ok((&action, visible)) = buttons.get(event.entity) else {
        return;
    };
    if !active(&menu, &screen) || !visible.get() {
        return;
    }
    match action {
        Zoom::Fit => viewport.fit = true,
        Zoom::In => viewport.zoom(1., None, config.settings().ui.attribute_graph),
        Zoom::Out => viewport.zoom(-1., None, config.settings().ui.attribute_graph),
    }
}

fn zoom_wheel(
    mut event: On<PointerScroll>,
    menu: Res<LauncherMenu>,
    screen: Res<State<LocalScreen>>,
    config: Res<ClientConfigStore>,
    pixels: Res<MouseScrollPixelsPerLine>,
    scale: Res<UiScale>,
    viewport: Single<(
        &mut Viewport,
        &ComputedNode,
        &UiGlobalTransform,
        &ComputedUiRenderTargetInfo,
        &InheritedVisibility,
    )>,
) {
    let (mut view, node, transform, target, visible) = viewport.into_inner();
    let steps = event.to_lines(&pixels).y;
    if !active(&menu, &screen) || !visible.get() || !steps.is_finite() || steps == 0. {
        return;
    }
    let point = event.pointer.position * target.scale_factor() / scale.0;
    let Some(anchor) = node.normalize_point(*transform, point) else {
        return;
    };
    if !anchor.is_finite() {
        return;
    }
    event.propagate(false);
    view.zoom(
        steps,
        Some(anchor + 0.5),
        config.settings().ui.attribute_graph,
    );
}

fn pan(
    mut event: On<PointerDrag>,
    menu: Res<LauncherMenu>,
    screen: Res<State<LocalScreen>>,
    config: Res<ClientConfigStore>,
    scale: Res<UiScale>,
    viewport: Single<(&ComputedNode, &mut ScrollPosition, &InheritedVisibility), With<Viewport>>,
) {
    let (node, mut scroll, visible) = viewport.into_inner();
    if !active(&menu, &screen)
        || !visible.get()
        || event.original_event_target() != event.entity
        || !Function::AttributeGraphPan.matches_pointer_button(config.settings(), event.button)
        || !event.delta.is_finite()
    {
        return;
    }
    event.propagate(false);
    let range = (node.content_size() - node.size()).max(Vec2::ZERO) * node.inverse_scale_factor();
    scroll.0 = (scroll.0 - event.delta / scale.0).clamp(Vec2::ZERO, range);
}

struct Drawing {
    topology: Arc<Dag<Name>>,
    sources: Vec<String>,
    layout: Layout<Name>,
}

#[derive(Default)]
pub(super) struct DisplayCache {
    drawing: Option<Drawing>,
    frame: Option<Frame>,
    marks: rendering::Marks,
}

#[derive(Clone, Copy, PartialEq)]
struct Frame {
    config: GraphViewConfig,
    viewport: Vec2,
    scroll: Vec2,
    offset: Vec2,
    zoom: f32,
    selected: Option<Name>,
}

impl Frame {
    fn cell(&self) -> Vec2 {
        Vec2::new(
            f32::from(self.config.column_spacing),
            f32::from(self.config.row_spacing),
        ) * self.zoom
    }

    fn project(&self, point: [f32; 2]) -> Vec2 {
        self.offset + Vec2::from_array(point) * self.cell()
    }
}

pub(super) fn sync(
    menu: Res<LauncherMenu>,
    library: Res<AttributeLibrary>,
    view: Res<View>,
    config: Res<ClientConfigStore>,
    time: Res<Time<Real>>,
    font: Res<LauncherFont>,
    mut cache: Local<DisplayCache>,
    viewport: Single<(Ref<ComputedNode>, &mut ScrollPosition, &mut Viewport)>,
    canvas: Single<(Entity, &mut Node), With<Canvas>>,
    mut text: Single<&mut Text, With<Magnification>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if *menu != LauncherMenu::Dev(DevPage::Attributes) {
        return;
    }
    let (computed, mut scroll, mut viewport) = viewport.into_inner();
    let size = computed.size() * computed.inverse_scale_factor();
    if size.min_element() <= 0. || !size.is_finite() {
        return;
    }
    let cfg = config.settings().ui.attribute_graph;
    let graph = &library.graph;
    let DisplayCache {
        drawing,
        frame,
        marks,
    } = &mut *cache;
    let changed = drawing.as_ref().is_none_or(|d| {
        !Arc::ptr_eq(&d.topology, &graph.analysis)
            || ((library.is_changed() || computed.is_changed() || menu.is_changed())
                && d.sources != graph.profile.source_order)
    });
    if changed {
        let sources = graph.profile.source_order.clone();
        let ranks: BTreeMap<_, _> = sources
            .iter()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i))
            .collect();
        let layout = graph.analysis.layered_layout(|name| ranks[name]);
        *drawing = Some(Drawing {
            topology: graph.analysis.clone(),
            sources,
            layout,
        });
    }
    let drawing = drawing.as_ref().expect("initialized layout");
    let selected = view
        .selected
        .filter(|n| drawing.layout.positions.contains_key(n));
    let previous = *frame;
    let mut next = Frame {
        config: cfg,
        viewport: size,
        scroll: scroll.0,
        offset: Vec2::ZERO,
        zoom: 1.,
        selected,
    };
    let natural = Vec2::from_array(drawing.layout.size) * next.cell();
    let fit = viewport.fit || viewport.target.is_none() || previous.is_none();
    if fit {
        let scale = if natural == Vec2::ZERO {
            1.
        } else {
            (size / natural).min_element()
        };
        next.zoom = clamp_zoom(if viewport.fit { scale } else { scale.min(1.) }, cfg);
        viewport.target = Some(next.zoom);
        viewport.fit = false;
        viewport.anchor = None;
        next.scroll = (natural * next.zoom - size) * 0.5;
    } else if let Some(old) = previous {
        let target = clamp_zoom(viewport.target.expect("initialized viewport"), cfg);
        let weight = -(-time.delta_secs() / UI_MOTION_INTERVAL.as_secs_f32()).exp_m1();
        let zoom = old.zoom + (target - old.zoom) * weight;
        next.zoom =
            if (target - zoom).abs() * natural.max_element() < computed.inverse_scale_factor() {
                target
            } else {
                zoom
            };
        if old.zoom != next.zoom || old.viewport != size || changed || old.config != cfg {
            let anchor = viewport.anchor.unwrap_or(Vec2::splat(0.5));
            let point = (scroll.0 + anchor * old.viewport - old.offset) / old.cell();
            let offset = (size - natural * next.zoom).max(Vec2::ZERO) * 0.5;
            next.scroll = point * next.cell() + offset - anchor * size;
            if next.zoom == target {
                viewport.anchor = None;
            }
        }
    }
    let extent = natural * next.zoom;
    next.offset = (size - extent).max(Vec2::ZERO) * 0.5;
    if !fit
        && let Some(name) = selected
        && (changed || previous.is_none_or(|f| f.selected != selected))
    {
        let center = next.project(drawing.layout.positions[name]);
        let radius = (next.cell() * 0.5).min(size * 0.5);
        next.scroll = next.scroll.max(center + radius - size).min(center - radius);
    }
    next.scroll = next
        .scroll
        .clamp(Vec2::ZERO, (extent - size).max(Vec2::ZERO));
    if scroll.0 != next.scroll {
        scroll.0 = next.scroll;
    }
    if !changed && previous == Some(next) {
        return;
    }
    *frame = Some(next);
    let (canvas, mut node) = canvas.into_inner();
    let total = extent.max(size);
    if node.width != px(total.x) || node.height != px(total.y) {
        node.width = px(total.x);
        node.height = px(total.y);
    }
    let caption = if drawing.layout.positions.is_empty() {
        "Empty graph".to_owned()
    } else {
        format!("{:.0}%", next.zoom * 100.)
    };
    if text.0 != caption {
        text.0 = caption;
    }
    marks.update(&mut commands, canvas, &font.0, drawing, next, &mut focus);
}
