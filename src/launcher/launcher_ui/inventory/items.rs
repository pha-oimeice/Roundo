use std::collections::{HashMap, HashSet};

use bevy::{
    color::palettes::css::{LIGHT_CORAL, PALE_GREEN},
    math::{DVec2, I64Vec2},
    prelude::*,
};
use roundo_inventory::ItemId;
use roundo_items::ItemInstanceId;

use super::{
    GridView, LocalControl, LocalInventory, PlacedItem, SELECTION_COLOR, checked_grid_cell,
    grid::Grid, interaction::hovered_cell, panels::Panels,
};
use crate::launcher::launcher_ui::DIVIDER;

#[derive(Clone, Copy, Component, Eq, Hash, PartialEq)]
pub(super) enum ItemTile {
    Item(ItemId),
    DropPreview(I64Vec2),
}

pub(super) struct ItemSelection {
    pub(super) id: ItemId,
    pub(super) instance: ItemInstanceId,
}

impl From<&PlacedItem> for ItemSelection {
    fn from(item: &PlacedItem) -> Self {
        Self {
            id: item.id,
            instance: item.instance.clone(),
        }
    }
}

impl ItemSelection {
    pub(super) fn matches(&self, item: &PlacedItem) -> bool {
        self.id == item.id && self.instance == item.instance
    }
}

pub(super) struct ItemDrag {
    members: HashMap<ItemId, ItemInstanceId>,
    anchor: IVec2,
    grab_point: DVec2,
    pub(super) pointer: Vec2,
}

impl ItemDrag {
    pub(super) fn begin(
        item: &PlacedItem,
        selected: &HashMap<ItemId, ItemInstanceId>,
        grab_point: DVec2,
        pointer: Vec2,
    ) -> Self {
        let members = if selected.get(&item.id) == Some(&item.instance) {
            selected.clone()
        } else {
            HashMap::from([(item.id, item.instance.clone())])
        };
        Self {
            members,
            anchor: item.cell,
            grab_point,
            pointer,
        }
    }

    fn carries(&self, item: &PlacedItem) -> bool {
        self.members.get(&item.id) == Some(&item.instance)
    }

    fn translation(&self, point: DVec2) -> DVec2 {
        point - self.grab_point
    }

    // The grabbed item's anchor determines one snap delta for the whole group.
    fn snapped_delta(&self, translation: DVec2) -> Option<I64Vec2> {
        let position = (self.anchor.as_dvec2() + translation).round();
        // Keep invalid anchors drawable; the commit still checks the i32 range.
        // Outside this range f64 cannot represent every adjacent grid cell.
        let exact_limit = DVec2::splat((1_u64 << f64::MANTISSA_DIGITS) as f64);
        position
            .abs()
            .cmple(exact_limit)
            .all()
            .then(|| position.as_i64vec2() - self.anchor.as_i64vec2())
    }

    pub(super) fn drop_at(
        &self,
        point: DVec2,
        inventory: &mut LocalInventory,
    ) -> Result<(), String> {
        let delta = self
            .snapped_delta(self.translation(point))
            .ok_or_else(|| "The destination is outside the item coordinate range".to_owned())?;
        inventory.move_items(&self.members, delta)
    }
}

fn tile_node(min: DVec2, span: f64) -> Option<Node> {
    let end = min + DVec2::ONE;
    if !(min.cmplt(DVec2::splat(span)).all() && end.cmpgt(DVec2::ZERO).all()) {
        return None;
    }
    let to_percent = |cells: f64| percent((cells / span * 100.0) as f32);
    Some(Node {
        position_type: PositionType::Absolute,
        left: to_percent(min.x),
        top: to_percent(min.y),
        width: to_percent(1.0),
        height: to_percent(1.0),
        border: UiRect::all(px(1)),
        ..Default::default()
    })
}

fn render_drop_preview(
    origin: DVec2,
    span: f64,
    occupied: &HashSet<IVec2>,
    targets: Vec<I64Vec2>,
    desired: &mut HashMap<ItemTile, (Node, ZIndex, BackgroundColor, BorderColor)>,
) {
    for cell in targets {
        let Some(node) = tile_node(origin + cell.as_dvec2(), span) else {
            continue;
        };
        let available = checked_grid_cell(cell).is_some_and(|cell| !occupied.contains(&cell));
        let color = Color::Srgba(if available { PALE_GREEN } else { LIGHT_CORAL });
        desired.insert(
            ItemTile::DropPreview(cell),
            (
                node,
                ZIndex(3),
                BackgroundColor(color.with_alpha(0.15)),
                BorderColor::all(color.with_alpha(0.35)),
            ),
        );
    }
}

pub(super) fn pick_item(cell: IVec2, entries: &[PlacedItem]) -> Option<&PlacedItem> {
    entries.iter().find(|item| item.cell == cell)
}

pub(super) fn render_inventory(
    control: Res<LocalControl>,
    viewport: Single<(Entity, &GridView)>,
    inventory: LocalInventory,
    mut tiles: Query<(
        Entity,
        &ItemTile,
        &mut Node,
        &mut ZIndex,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
    mut decorations: ParamSet<(Panels, Grid)>,
    mut last_error: Local<Option<String>>,
    mut commands: Commands,
) {
    if !control.inventory_open() {
        *last_error = None;
        return;
    }
    let (viewport, view) = *viewport;
    let span = view.visible_span;
    let entries = inventory.snapshot();
    decorations
        .p0()
        .render(view, entries.as_deref().map_err(String::as_str));
    if view.modify.is_some() {
        return;
    }
    let drag = view
        .gesture
        .as_ref()
        .and_then(|gesture| gesture.active_item_drag())
        .map(|drag| {
            let translation = drag.translation(view.grid_point(drag.pointer));
            (drag, translation, drag.snapped_delta(translation))
        });
    let marquee = view
        .gesture
        .as_ref()
        .and_then(|gesture| gesture.selection_box());
    let origin = view.origin_offset();
    let mut occupied = HashSet::new();
    let mut targets = Vec::new();
    let mut desired = HashMap::new();
    match &entries {
        Ok(entries) => {
            *last_error = None;
            let hovered = if drag.is_none() && !view.selecting_area() {
                hovered_cell(view)
                    .and_then(|cell| pick_item(cell, entries))
                    .map(|item| item.id)
            } else {
                None
            };
            for item in entries {
                let min = origin + item.cell.as_dvec2();
                let dragging = drag.filter(|(drag, _, _)| drag.carries(item));
                let (min, layer) = match dragging {
                    Some((_, translation, delta)) => {
                        if let Some(delta) = delta {
                            targets.push(item.cell.as_i64vec2() + delta);
                        }
                        (min + translation, 4)
                    }
                    None => {
                        occupied.insert(item.cell);
                        (min, 2)
                    }
                };
                let Some(node) = tile_node(min, span) else {
                    continue;
                };
                let selected = if let Some(area) = &marquee {
                    area.intersects_cell(item.cell)
                } else {
                    view.selected.get(&item.id) == Some(&item.instance)
                };
                let border = BorderColor::all(if selected {
                    SELECTION_COLOR
                } else {
                    Color::WHITE
                });
                let fill = BackgroundColor(if dragging.is_some() {
                    DIVIDER.with_alpha(0.55)
                } else if hovered == Some(item.id) {
                    DIVIDER.mix(&SELECTION_COLOR, 0.1)
                } else {
                    DIVIDER
                });
                desired.insert(ItemTile::Item(item.id), (node, ZIndex(layer), fill, border));
            }
        }
        Err(error) => {
            if last_error.as_ref() != Some(error) {
                error!("Cannot display player inventory: {error}");
                *last_error = Some(error.clone());
            }
        }
    }
    render_drop_preview(origin, span, &occupied, targets, &mut desired);
    decorations
        .p1()
        .render(&mut commands, viewport, view, &occupied);
    for (entity, tile, mut node, mut layer, mut fill, mut border) in &mut tiles {
        if let Some((layout, z, background, outline)) = desired.remove(tile) {
            node.set_if_neq(layout);
            layer.set_if_neq(z);
            fill.set_if_neq(background);
            border.set_if_neq(outline);
        } else {
            commands.entity(entity).despawn();
        }
    }
    for (tile, (node, layer, fill, border)) in desired {
        commands.spawn((
            ChildOf(viewport),
            tile,
            node,
            layer,
            fill,
            border,
            Pickable::IGNORE,
        ));
    }
}
