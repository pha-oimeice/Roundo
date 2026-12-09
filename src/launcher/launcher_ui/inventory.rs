use std::collections::HashMap;

use bevy::{
    color::palettes::css::LIGHT_SKY_BLUE,
    input::InputSystems,
    input::mouse::MouseScrollPixelsPerLine,
    math::DVec2,
    picking::{PickingSystems, events::PointerScroll, pointer::PointerInput},
    prelude::*,
    ui::LayoutConfig,
};
use roundo_inventory::ItemId;
use roundo_items::ItemInstanceId;

use super::super::local_game::{
    FactoryManagerMode, LocalControl, LocalScreen,
    player_inventory::{LocalInventory, PlacedItem, checked_grid_cell},
};
use super::{
    BACKGROUND, LauncherFont, MENU_PANEL_INSET, UI_MOTION_INTERVAL, cursor_motion::CursorMotion,
    show_node,
};

mod grid;
mod interaction;
mod items;
mod panels;

const MIN_VISIBLE_CELLS: u8 = 1;
const MAX_VISIBLE_CELLS: u8 = 21;
const CELLS_PER_ZOOM_STEP: f64 = 2.0;
const SELECTION_COLOR: Color = Color::Srgba(LIGHT_SKY_BLUE);

pub(super) struct InventoryUiPlugin;

impl Plugin for InventoryUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InventoryPointer>()
            .add_systems(OnEnter(LocalScreen::Game), spawn_inventory)
            .add_systems(
                PreUpdate,
                interaction::route_pointer
                    .in_set(InventoryPointerRouting)
                    .after(InputSystems)
                    .after(PickingSystems::Hover)
                    .run_if(in_state(LocalScreen::Game)),
            )
            .add_systems(
                Update,
                (sync_inventory, items::render_inventory)
                    .chain()
                    .run_if(in_state(LocalScreen::Game)),
            );
    }
}

#[derive(SystemSet, Debug, Hash, Clone, PartialEq, Eq)]
pub(super) struct InventoryPointerRouting;

#[derive(Resource, Default)]
pub(super) struct InventoryPointer {
    pub(super) inputs: Vec<PointerInput>,
    pub(super) secondary_claimed: bool,
}

#[derive(Component)]
struct InventoryRoot;

#[derive(Component)]
pub(super) struct GridView {
    center: DVec2,
    visible_span: f64,
    // Keep the chosen zoom for the local game session, even while the viewport is hidden.
    target_cells: u8,
    scroll_remainder: f64,
    hover_position: Option<Vec2>,
    gesture: Option<interaction::Gesture>,
    inspect: Option<items::ItemSelection>,
    selected: HashMap<ItemId, ItemInstanceId>,
    modify: Option<items::ItemSelection>,
    notice: Option<String>,
}

impl Default for GridView {
    fn default() -> Self {
        Self {
            center: DVec2::ZERO,
            visible_span: f64::from(MAX_VISIBLE_CELLS),
            target_cells: MAX_VISIBLE_CELLS,
            scroll_remainder: 0.0,
            hover_position: None,
            gesture: None,
            inspect: None,
            selected: HashMap::new(),
            modify: None,
            notice: None,
        }
    }
}

impl GridView {
    fn origin_offset(&self) -> DVec2 {
        DVec2::splat((self.visible_span - 1.0) * 0.5) - self.center
    }

    fn grid_point(&self, normalized: Vec2) -> DVec2 {
        // In grid space the upper-left corner of a cell is an integer point.
        normalized.as_dvec2() * self.visible_span + self.center + 0.5
    }

    pub(super) fn back(&mut self) -> bool {
        self.modify.take().is_some() || self.gesture.take().is_some()
    }

    fn selecting_area(&self) -> bool {
        self.gesture
            .as_ref()
            .is_some_and(interaction::Gesture::selecting_area)
    }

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

fn spawn_inventory(mut commands: Commands, font: Res<LauncherFont>) {
    let side = vmin(80);
    let root = commands
        .spawn((
            InventoryRoot,
            DespawnOnExit(LocalScreen::Game),
            GlobalZIndex(2),
            Visibility::Hidden,
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                right: MENU_PANEL_INSET,
                top: MENU_PANEL_INSET,
                width: side,
                height: side,
                ..Default::default()
            },
            Pickable::IGNORE,
        ))
        .id();
    let viewport = commands
        .spawn((
            ChildOf(root),
            GridView::default(),
            Node {
                width: percent(100),
                height: percent(100),
                overflow: Overflow::clip(),
                ..Default::default()
            },
            LayoutConfig {
                use_rounding: false,
            },
            BackgroundColor(BACKGROUND),
            Outline::default(),
            Pickable::default(),
        ))
        .observe(zoom)
        .id();
    grid::spawn_origin(&mut commands, viewport);
    panels::spawn(&mut commands, root, viewport, &font.0);
}

fn sync_inventory(
    control: Res<LocalControl>,
    factory: Option<Res<FactoryManagerMode>>,
    time: Res<Time<Real>>,
    root: Single<(&mut Node, &mut Visibility), (With<InventoryRoot>, Without<GridView>)>,
    viewport: Single<(&mut GridView, &mut Node, &mut Visibility, &ComputedNode)>,
    mut cursor: ResMut<CursorMotion>,
) {
    let show = control.inventory_open();
    let (mut root_node, mut root_visibility) = root.into_inner();
    if factory.is_some() && !show {
        // Moving between the space and its menus does not reset the player's inventory view.
        root_visibility.set_if_neq(Visibility::Hidden);
        return;
    }
    if show {
        root_visibility.set_if_neq(Visibility::Inherited);
    }
    let (mut view, mut node, mut visibility, computed) = viewport.into_inner();
    if show != (root_node.display != Display::None) {
        if show {
            view.center = DVec2::ZERO;
        } else {
            view.gesture = None;
            view.inspect = None;
            view.selected.clear();
            view.modify = None;
            view.notice = None;
            view.scroll_remainder = 0.0;
            view.visible_span = f64::from(view.target_cells);
            if *control == LocalControl::Playing {
                cursor.recenter();
            }
        }
        show_node(&mut root_node, &mut root_visibility, show);
    }
    let show_grid = show && view.modify.is_none();
    if show_grid != (node.display != Display::None) {
        show_node(&mut node, &mut visibility, show_grid);
    }
    if show_grid && !view.selecting_area() && view.visible_span != f64::from(view.target_cells) {
        view.advance_zoom(time.delta_secs_f64(), computed.size().x);
    }
}

fn zoom(
    mut event: On<PointerScroll>,
    control: Res<LocalControl>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut view: Single<&mut GridView>,
) {
    let lines = event.to_lines(&pixels_per_line).y;
    if control.inventory_open()
        && view.modify.is_none()
        && !view.selecting_area()
        && lines.is_finite()
        && lines != 0.0
    {
        view.zoom(lines);
        event.propagate(false);
    }
}
