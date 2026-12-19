//! Persistent graph viewport. Only the scroll container moves when panning;
//! wheel zoom is local to this container, not the launcher's other scroll areas.

mod interaction;
mod rendering;

use super::{
    Action, DevPage, Edge, Endpoints, LauncherFont, LauncherMenu, LocalScreen, Mode, Name, View,
    button, label,
};
use crate::launcher::{
    attribute_library::AttributeLibrary,
    config_store::ClientConfigStore,
    launcher_ui::{BACKGROUND, DIVIDER, UI_MOTION_INTERVAL, list_button, list_label},
};
use bevy::{
    feathers::controls::FeathersScrollbar,
    input::mouse::MouseScrollPixelsPerLine,
    input_focus::InputFocus,
    picking::events::PointerScroll,
    prelude::*,
    scene::Scene,
    ui::{ComputedUiRenderTargetInfo, LayoutConfig, UiGlobalTransform, UiScale, UiTransform},
    ui_widgets::{Activate, ControlOrientation},
};
use interaction::Preview;
pub(super) use interaction::{Click, Placements, PointerState, route_pointer};
use roundo_infrastructure::{
    dsa::data_structure::graph::dag::{Dag, layout::Layout},
    user_config::GraphViewConfig,
};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Component, Clone, Default)]
pub(super) struct EdgeMenu;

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
            Node { align_items: AlignItems::Center, column_gap: px(8), padding: {UiRect::all(px(8))} }
            Children [
                @button(font.clone(), "View", Action::Mode(Mode::View))
                --
                @button(font.clone(), "Edit", Action::Mode(Mode::Edit))
                --
                @label(font.clone(), "") Hint
            ]
            --
            Node { flex_grow: 1.0, min_height: px(0), flex_basis: px(0) }
            Children [
                #Viewport
                Viewport
                ScrollPosition
                LayoutConfig { use_rounding: false }
                Node { flex_basis: px(0), flex_grow: 1.0, min_width: px(0), min_height: px(0), overflow: {Overflow::scroll()} }
                on(zoom_wheel)
                Children [
                    Canvas
                    Pickable::IGNORE
                    Node { flex_shrink: 0.0, overflow: {Overflow::clip()} }
                ]
                --
                @FeathersScrollbar { @target: #Viewport, @orientation: ControlOrientation::Vertical }
                Node { width: px(8), flex_shrink: 0.0 }
                --
                EdgeMenu
                Visibility::Hidden
                ZIndex(1)
                Node {
                    display: Display::None, position_type: PositionType::Absolute,
                    flex_direction: FlexDirection::Column, row_gap: px(4), padding: {UiRect::all(px(6))},
                    border: {UiRect::all(px(1))}, border_radius: {BorderRadius::all(px(8))},
                }
                BackgroundColor(BACKGROUND)
                BorderColor::all(DIVIDER)
                Children [
                    @button(font.clone(), "Reverse", Action::ReverseEdge)
                    --
                    @button(font.clone(), "Delete", Action::DeleteEdge)
                ]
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

pub(super) fn sync_edge_menu(
    menu: Res<LauncherMenu>,
    cache: Res<DisplayCache>,
    pointer: Res<PointerState>,
    popup: Single<(Entity, &mut Node, &mut UiTransform, &mut Visibility), With<EdgeMenu>>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
) {
    let (entity, mut node, mut transform, mut visibility) = popup.into_inner();
    if *menu == LauncherMenu::Dev(DevPage::Attributes)
        && let Some((edge, anchor)) = pointer.edge
        && let Some(frame) = cache.frame
        && frame.selected_edge == Some(edge)
        && !matches!(frame.preview, Some(Preview::Move(..) | Preview::Wire(..)))
    {
        let point = frame.project(anchor.to_array()) - frame.scroll;
        if Rect::from_corners(Vec2::ZERO, frame.viewport).contains(point) {
            super::super::show_node(&mut node, &mut visibility, true);
            // The popup is a sibling of the scroller: it must not enlarge the canvas.
            let left = point.x > frame.viewport.x * 0.5;
            let above = point.y > frame.viewport.y * 0.5;
            node.left = px(point.x + if left { -6. } else { 6. });
            node.top = px(point.y + if above { -6. } else { 6. });
            *transform = UiTransform::from_xy(
                percent(if left { -100 } else { 0 }),
                percent(if above { -100 } else { 0 }),
            );
            return;
        }
    }
    if node.display != Display::None {
        if focus
            .get()
            .is_some_and(|id| parents.iter_ancestors(id).any(|p| p == entity))
        {
            focus.clear();
        }
        super::super::show_node(&mut node, &mut visibility, false);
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

#[derive(Component, Clone, Default)]
pub(super) struct Hint;

struct Drawing {
    topology: Arc<Dag<Name>>,
    sources: Vec<String>,
    layout: Layout<Name>,
    origin: Vec2,
}

#[derive(Default, Resource)]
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
    endpoints: Endpoints,
    hovered: Option<Name>,
    selected_edge: Option<Edge>,
    hovered_edge: Option<Edge>,
    preview: Option<Preview>,
}

impl Endpoints {
    /// An edge u → v is on a directed start-to-end path iff start reaches u
    /// and v reaches end. The DAG caches strict closures, so include equality.
    pub(super) fn allows(self, dag: &Dag<Name>, (u, v): Edge) -> bool {
        let (Some(start), Some(end)) = (self.start, self.end) else {
            return true;
        };
        (u == start || dag.nodes[start].descendants.contains(u))
            && (v == end || dag.nodes[end].ancestors.contains(v))
    }
}

impl Frame {
    fn interactive(self, drawing: &Drawing, edge: Edge) -> bool {
        self.selected_edge.is_none_or(|selected| selected == edge)
            && self.endpoints.allows(&drawing.topology, edge)
    }

    fn cell(&self) -> Vec2 {
        Vec2::new(
            f32::from(self.config.column_spacing),
            f32::from(self.config.row_spacing),
        ) * self.zoom
    }

    fn project(&self, point: [f32; 2]) -> Vec2 {
        self.offset + Vec2::from_array(point) * self.cell()
    }

    fn radius(&self) -> f32 {
        f32::from(self.config.node_diameter) * self.zoom * 0.5
    }

    fn center(&self, drawing: &Drawing, name: Name) -> Vec2 {
        if let Some(Preview::Move(node, point)) = self.preview
            && node == name
        {
            return point;
        }
        self.project(drawing.layout.positions[name])
    }
}

pub(super) fn sync(
    menu: Res<LauncherMenu>,
    library: Res<AttributeLibrary>,
    view: Res<View>,
    config: Res<ClientConfigStore>,
    time: Res<Time<Real>>,
    font: Res<LauncherFont>,
    mut cache: ResMut<DisplayCache>,
    pointer: Res<PointerState>,
    mut placements: ResMut<Placements>,
    viewport: Single<(Ref<ComputedNode>, &mut ScrollPosition, &mut Viewport)>,
    canvas: Single<(Entity, &mut Node), With<Canvas>>,
    mut text: Single<&mut Text, With<Magnification>>,
    mut hint: Single<&mut Text, (With<Hint>, Without<Magnification>)>,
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
    let changed = placements.is_changed()
        || drawing.as_ref().is_none_or(|d| {
            !Arc::ptr_eq(&d.topology, &graph.analysis) || d.sources != graph.profile.source_order
        });
    if changed {
        let sources = graph.profile.source_order.clone();
        let ranks: BTreeMap<_, _> = sources
            .iter()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i))
            .collect();
        let mut layout = graph.analysis.layered_layout(|name| ranks[name]);
        // Grow symmetrically into the empty margins so a drop does not recenter the graph.
        let middle = Vec2::from_array(layout.size) * 0.5;
        let mut half = middle;
        placements.0.retain(|name, position| {
            if graph.analysis.sources.contains(name) || !layout.positions.contains_key(name) {
                return false;
            }
            layout.positions.insert(name, position.to_array());
            half = half.max((*position - middle).abs() + 0.5);
            true
        });
        for (&(from, to), route) in &mut layout.routes {
            if placements.0.contains_key(from) || placements.0.contains_key(to) {
                *route = vec![layout.positions[from], layout.positions[to]];
            }
        }
        layout.size = (half * 2.).to_array();
        *drawing = Some(Drawing {
            topology: graph.analysis.clone(),
            sources,
            layout,
            origin: middle - half,
        });
    }
    let drawing = drawing.as_ref().expect("initialized layout");
    let previous = *frame;
    let mut next = Frame {
        config: cfg,
        viewport: size,
        scroll: scroll.0,
        offset: Vec2::ZERO,
        zoom: 1.,
        endpoints: view.endpoints,
        hovered: None,
        selected_edge: None,
        hovered_edge: None,
        preview: None,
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
            let offset =
                (size - natural * next.zoom).max(Vec2::ZERO) * 0.5 - drawing.origin * next.cell();
            next.scroll = point * next.cell() + offset - anchor * size;
            if next.zoom == target {
                viewport.anchor = None;
            }
        }
    }
    let extent = natural * next.zoom;
    next.offset = (size - extent).max(Vec2::ZERO) * 0.5 - drawing.origin * next.cell();
    next.scroll = next
        .scroll
        .clamp(Vec2::ZERO, (extent - size).max(Vec2::ZERO));
    if scroll.0 != next.scroll {
        scroll.0 = next.scroll;
    }
    pointer.decorate(&mut next, drawing, view.mode, time.elapsed());
    let message = match (view.mode, next.preview) {
        (_, Some(Preview::Pair(..))) => "Click the destination node to create the edge.",
        (Mode::Edit, _) => "Hold and drag to a non-neighbor to connect.",
        (Mode::View, _) => "Double-click: start · Click: end · Hold and drag to move.",
    };
    if hint.0 != message {
        hint.0 = message.into();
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
