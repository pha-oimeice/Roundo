use bevy::{
    color::Hsla,
    input::mouse::MouseScrollPixelsPerLine,
    math::DVec2,
    picking::{
        events::{PointerCancel, PointerDrag, PointerDragEnd, PointerDragStart, PointerScroll},
        pointer::{PointerButton, PointerId},
    },
    prelude::*,
    ui::{LayoutConfig, UiTransform, Val2},
    window::PrimaryWindow,
};

use super::super::{
    config_store::ClientConfigStore,
    local_game::{
        LocalControl, LocalScreen,
        player_inventory::{LocalInventory, PlacedItem, Placement},
    },
    local_input::{Function, inventory_drag_button},
};
use super::{
    MENU_PANEL_INSET, SIDEBAR, UI_MOTION_INTERVAL, cursor_motion::CursorMotion, show_node,
};

mod items;

const MIN_VISIBLE_CELLS: u8 = 1;
const MAX_VISIBLE_CELLS: u8 = 21;
const CELLS_PER_ZOOM_STEP: f64 = 2.0;

pub(super) struct InventoryUiPlugin;

impl Plugin for InventoryUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(LocalScreen::Game), spawn_inventory)
            .add_systems(
                Update,
                (sync_inventory, render_grid, items::render_items)
                    .chain()
                    .run_if(in_state(LocalScreen::Game)),
            );
    }
}

#[derive(Component)]
struct GridView {
    center: DVec2,
    visible_span: f64,
    // Keep the chosen zoom for the local game session, even while the viewport is hidden.
    target_cells: u8,
    scroll_remainder: f64,
    drag: Option<Drag>,
}

struct Drag {
    button: PointerButton,
    action: DragAction,
}

enum DragAction {
    Pan,
    MoveItem(items::ItemDrag),
}

impl Default for GridView {
    fn default() -> Self {
        Self {
            center: DVec2::ZERO,
            visible_span: f64::from(MAX_VISIBLE_CELLS),
            target_cells: MAX_VISIBLE_CELLS,
            scroll_remainder: 0.0,
            drag: None,
        }
    }
}

impl GridView {
    fn zoom(&mut self, lines: f32) {
        let total = self.scroll_remainder + f64::from(lines);
        let min = f64::from(MIN_VISIBLE_CELLS);
        let max = f64::from(MAX_VISIBLE_CELLS);
        let target =
            (f64::from(self.target_cells) - total.trunc() * CELLS_PER_ZOOM_STEP).clamp(min, max);
        self.target_cells = target as u8;
        self.scroll_remainder = if (target == min && total > 0.0) || (target == max && total < 0.0)
        {
            0.0
        } else {
            total.fract()
        };
    }

    fn advance_zoom(&mut self, delta_seconds: f64, viewport_width: f32) {
        let target = f64::from(self.target_cells);
        let weight = -(-delta_seconds / UI_MOTION_INTERVAL.as_secs_f64()).exp_m1();
        let next = self.visible_span + (target - self.visible_span) * weight;
        // At this scale the remaining change is less than half a physical pixel per edge.
        self.visible_span = if (target - next).abs() * f64::from(viewport_width) <= next.min(target)
        {
            target
        } else {
            next
        };
    }
}

#[derive(Clone, Copy)]
enum GridAxis {
    X,
    Y,
}

#[derive(Component)]
struct GridMark {
    axis: GridAxis,
    kind: GridMarkKind,
}

enum GridMarkKind {
    OriginCell,
    Line(u8),
}

fn spawn_inventory(mut commands: Commands) {
    let side = vmin(80);
    let viewport = commands
        .spawn((
            GridView::default(),
            DespawnOnExit(LocalScreen::Game),
            GlobalZIndex(2),
            Visibility::Hidden,
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                left: MENU_PANEL_INSET,
                top: percent(50),
                width: side,
                height: side,
                overflow: Overflow::clip(),
                ..Default::default()
            },
            UiTransform::from_translation(Val2::percent(0, -50)),
            LayoutConfig {
                use_rounding: false,
            },
            BackgroundColor(SIDEBAR),
            Outline::default(),
            Pickable::default(),
        ))
        .observe(start_drag)
        .observe(drag)
        .observe(end_drag)
        .observe(cancel_drag)
        .observe(zoom)
        .id();

    let origin_color = Color::Hsla(Hsla {
        hue: 0.0,
        ..Hsla::from(SIDEBAR)
    });
    // Reuse a bounded set of lines in front of the zero column and row fills.
    for axis in [GridAxis::X, GridAxis::Y] {
        let marks = std::iter::once((GridMarkKind::OriginCell, origin_color, ZIndex(0))).chain(
            (0..MAX_VISIBLE_CELLS)
                .map(|index| (GridMarkKind::Line(index), Color::WHITE, ZIndex(1))),
        );
        for (kind, color, layer) in marks {
            commands.spawn((
                ChildOf(viewport),
                GridMark { axis, kind },
                Node {
                    display: Display::None,
                    position_type: PositionType::Absolute,
                    left: px(0),
                    top: px(0),
                    width: percent(100),
                    height: percent(100),
                    ..Default::default()
                },
                BackgroundColor(color),
                layer,
                Pickable::IGNORE,
            ));
        }
    }
}

fn sync_inventory(
    control: Res<LocalControl>,
    time: Res<Time<Real>>,
    viewport: Single<(&mut GridView, &mut Node, &mut Visibility, &ComputedNode)>,
    mut cursor: ResMut<CursorMotion>,
) {
    let show = *control == LocalControl::Inventory;
    let (mut view, mut node, mut visibility, computed) = viewport.into_inner();
    if show != (node.display != Display::None) {
        if show {
            view.center = DVec2::ZERO;
        } else {
            view.drag = None;
            view.scroll_remainder = 0.0;
            view.visible_span = f64::from(view.target_cells);
            if *control == LocalControl::Playing {
                cursor.recenter();
            }
        }
        show_node(&mut node, &mut visibility, show);
    }
    if show && view.visible_span != f64::from(view.target_cells) {
        view.advance_zoom(time.delta_secs_f64(), computed.size().x);
    }
}

fn render_grid(view: Single<Ref<GridView>>, mut marks: Query<(&GridMark, &mut Node)>) {
    if !view.is_changed() {
        return;
    }
    let visible = view.visible_span;
    // The zero cell spans [-0.5, 0.5]. Both fills and boundaries use the animated view span.
    let half_span_to_boundary = DVec2::splat((visible - 1.0) * 0.5);
    let origin_offset = half_span_to_boundary - view.center;
    let first_line =
        (half_span_to_boundary - view.center.rem_euclid(DVec2::ONE)).rem_euclid(DVec2::ONE);
    let to_percent = |cells: f64| percent((cells / visible * 100.0) as f32);
    for (mark, mut node) in &mut marks {
        let geometry = match mark.kind {
            GridMarkKind::OriginCell => {
                let offset = match mark.axis {
                    GridAxis::X => origin_offset.x,
                    GridAxis::Y => origin_offset.y,
                };
                let start = offset.clamp(0.0, visible);
                let end = (offset + 1.0).clamp(0.0, visible);
                (start < end).then_some((start, to_percent(end - start)))
            }
            GridMarkKind::Line(index) => {
                let first = match mark.axis {
                    GridAxis::X => first_line.x,
                    GridAxis::Y => first_line.y,
                };
                let offset = first + f64::from(index);
                // The outline already draws the viewport edges.
                (offset > 0.0 && offset < visible).then_some((offset, px(1)))
            }
        };
        let display = if geometry.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let Some((offset, thickness)) = geometry else {
            continue;
        };
        let position = to_percent(offset);
        match mark.axis {
            GridAxis::X if (node.left, node.width) != (position, thickness) => {
                node.left = position;
                node.width = thickness;
            }
            GridAxis::Y if (node.top, node.height) != (position, thickness) => {
                node.top = position;
                node.height = thickness;
            }
            _ => {}
        }
    }
}

fn start_drag(
    mut event: On<PointerDragStart>,
    control: Res<LocalControl>,
    config: Res<ClientConfigStore>,
    mut view: Single<&mut GridView>,
    inventory: LocalInventory,
) {
    if *control != LocalControl::Inventory
        || event.pointer.id != PointerId::Mouse
        || view.drag.is_some()
    {
        return;
    }
    let matches = |function: Function| {
        function
            .bound_keys(config.settings())
            .any(|key| inventory_drag_button(key) == Some(event.button))
    };
    let mut action = None;
    if matches(Function::InventoryMoveItem) {
        let Some(hit) = event.hit.position else {
            error!("Inventory drag needs the viewport hit position");
            return;
        };
        // Bevy retains the hit from the original press, normalized around the viewport center.
        let entries = match inventory.snapshot() {
            Ok(entries) => entries,
            Err(error) => {
                warn!("Cannot start inventory item drag: {error}");
                return;
            }
        };
        action = items::pick_item(&view, hit.truncate(), entries)
            .map(|item| DragAction::MoveItem(items::ItemDrag::begin(item)));
    }
    if action.is_none() && matches(Function::InventoryPan) {
        action = Some(DragAction::Pan);
    }
    if let Some(action) = action {
        view.drag = Some(Drag {
            button: event.button,
            action,
        });
        event.propagate(false);
    }
}

fn drag(
    mut event: On<PointerDrag>,
    control: Res<LocalControl>,
    window: Single<&Window, With<PrimaryWindow>>,
    view: Single<(&ComputedNode, &mut GridView)>,
    mut inventory: LocalInventory,
) {
    let (node, mut view) = view.into_inner();
    if *control != LocalControl::Inventory
        || event.pointer.id != PointerId::Mouse
        || !event.delta.is_finite()
    {
        return;
    }
    // Pointer movement is in window logical pixels; UI layout uses physical pixels.
    let width = node.size().x / window.scale_factor();
    if width <= 0.0
        || view
            .drag
            .as_ref()
            .is_none_or(|drag| drag.button != event.button)
    {
        return;
    }
    let delta = event.delta.as_dvec2() * (view.visible_span / f64::from(width));
    let view = &mut *view;
    match &mut view.drag.as_mut().expect("active inventory drag").action {
        DragAction::Pan => view.center -= delta,
        DragAction::MoveItem(item) => {
            if let Err(error) = item.follow(delta, &mut inventory) {
                warn!("Cannot move inventory item: {error}");
                view.drag = None;
            }
        }
    }
    event.propagate(false);
}

fn end_drag(mut event: On<PointerDragEnd>, mut view: Single<&mut GridView>) {
    if event.pointer.id == PointerId::Mouse
        && view
            .drag
            .as_ref()
            .is_some_and(|drag| drag.button == event.button)
    {
        view.drag = None;
        event.propagate(false);
    }
}

fn cancel_drag(event: On<PointerCancel>, mut view: Single<&mut GridView>) {
    if event.pointer.id == PointerId::Mouse {
        view.drag = None;
    }
}

fn zoom(
    mut event: On<PointerScroll>,
    control: Res<LocalControl>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut view: Single<&mut GridView>,
) {
    let lines = event.to_lines(&pixels_per_line).y;
    if *control == LocalControl::Inventory && lines.is_finite() && lines != 0.0 {
        view.zoom(lines);
        event.propagate(false);
    }
}
