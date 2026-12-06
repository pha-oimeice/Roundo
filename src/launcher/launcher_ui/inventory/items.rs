use std::{cmp::Reverse, collections::HashMap};

use bevy::{math::DVec2, prelude::*};
use roundo_inventory::ItemId;
use roundo_items::ItemInstanceId;

use super::{
    GridView, LocalControl, LocalInventory, PlacedItem, Placement, SELECTION_COLOR, grid::Grid,
    panels::Panels,
};
use crate::launcher::launcher_ui::DIVIDER;

#[derive(Component)]
pub(super) struct ItemTile(ItemId);

pub(super) struct ItemSelection {
    id: ItemId,
    instance: ItemInstanceId,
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
    position: DVec2,
    cell: IVec2,
}

impl ItemDrag {
    pub(super) fn begin(item: &PlacedItem, selected: &HashMap<ItemId, ItemInstanceId>) -> Self {
        let members = if selected.get(&item.id) == Some(&item.instance) {
            selected.clone()
        } else {
            HashMap::from([(item.id, item.instance.clone())])
        };
        Self {
            members,
            position: item.placement.position.as_dvec2(),
            cell: item.placement.position,
        }
    }

    pub(super) fn follow(
        &mut self,
        delta: DVec2,
        inventory: &mut LocalInventory,
    ) -> Result<bool, String> {
        self.position += delta;
        let position = self.position.round();
        if !position.cmpge(DVec2::splat(f64::from(i32::MIN))).all()
            || !position.cmple(DVec2::splat(f64::from(i32::MAX))).all()
        {
            return Err("The destination is outside the item coordinate range".into());
        }
        let cell = position.as_ivec2();
        if cell == self.cell {
            return Ok(false);
        }
        inventory.move_items(&self.members, cell.as_i64vec2() - self.cell.as_i64vec2())?;
        self.cell = cell;
        Ok(true)
    }
}

pub(super) fn item_bounds(view: &GridView, placement: Placement) -> (DVec2, DVec2) {
    let (min, end) = placement.bounds();
    let origin = view.origin_offset();
    (origin + min.as_dvec2(), origin + end.as_dvec2())
}

pub(super) fn pick_item(cell: IVec2, entries: &[PlacedItem]) -> Option<&PlacedItem> {
    entries
        .iter()
        .filter(|item| item.placement.contains(cell))
        .max_by_key(|item| stacking_key(item))
}

fn stacking_key(item: &PlacedItem) -> (Reverse<u64>, ItemId) {
    let size = item.placement.size;
    (Reverse(u64::from(size.x) * u64::from(size.y)), item.id)
}

pub(super) fn render_inventory(
    control: Res<LocalControl>,
    viewport: Single<(Entity, &GridView)>,
    mut inventory: LocalInventory,
    mut tiles: Query<(Entity, &ItemTile, &mut Node, &mut ZIndex, &mut BorderColor)>,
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
    let mut visible = Vec::new();
    match &entries {
        Ok(entries) => {
            *last_error = None;
            for item in entries {
                let (min, max) = item_bounds(view, item.placement);
                if min.cmplt(DVec2::splat(span)).all() && max.cmpgt(DVec2::ZERO).all() {
                    visible.push((item, min));
                }
            }
        }
        Err(error) => {
            if last_error.as_ref() != Some(error) {
                error!("Cannot display player inventory: {error}");
                *last_error = Some(error.clone());
            }
        }
    }
    decorations.p1().render(
        &mut commands,
        viewport,
        view,
        visible.iter().map(|(item, _)| item.placement),
    );
    // Paint the smallest item on top, breaking area ties in the same way as picking.
    visible.sort_unstable_by_key(|(item, _)| stacking_key(item));
    let to_percent = |cells: f64| percent((cells / span * 100.0) as f32);
    let marquee = view
        .gesture
        .as_ref()
        .and_then(|gesture| gesture.selection_box());
    let mut desired = visible
        .into_iter()
        .enumerate()
        .map(|(index, (item, min))| {
            let size = item.placement.size.as_dvec2();
            let layer = i32::try_from(index + 2).expect("visible item stacking index");
            let node = Node {
                position_type: PositionType::Absolute,
                left: to_percent(min.x),
                top: to_percent(min.y),
                width: to_percent(size.x),
                height: to_percent(size.y),
                border: UiRect::all(px(1)),
                ..Default::default()
            };
            let selected = if let Some(area) = &marquee {
                area.intersects(item.placement)
            } else {
                view.selected.get(&item.id) == Some(&item.instance)
            };
            let border = BorderColor::all(if selected {
                SELECTION_COLOR
            } else {
                Color::WHITE
            });
            (item.id, (node, ZIndex(layer), border))
        })
        .collect::<HashMap<_, _>>();
    for (entity, item, mut node, mut layer, mut color) in &mut tiles {
        if let Some((layout, index, border)) = desired.remove(&item.0) {
            node.set_if_neq(layout);
            layer.set_if_neq(index);
            color.set_if_neq(border);
        } else {
            commands.entity(entity).despawn();
        }
    }
    for (id, (node, layer, border)) in desired {
        commands.spawn((
            ChildOf(viewport),
            ItemTile(id),
            node,
            layer,
            BackgroundColor(DIVIDER.with_alpha(0.1)),
            border,
            Pickable::IGNORE,
        ));
    }
}
