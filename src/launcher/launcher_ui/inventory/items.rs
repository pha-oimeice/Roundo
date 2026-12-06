use std::collections::HashMap;

use bevy::{math::DVec2, prelude::*};
use roundo_inventory::ItemId;
use roundo_items::ItemInstanceId;

use super::{GridView, LocalControl, LocalInventory, PlacedItem, Placement};
use crate::launcher::launcher_ui::DIVIDER;

#[derive(Component)]
pub(super) struct ItemTile(ItemId);

pub(super) struct ItemDrag {
    id: ItemId,
    instance: ItemInstanceId,
    position: DVec2,
}

impl ItemDrag {
    pub(super) fn begin(item: PlacedItem) -> Self {
        Self {
            id: item.id,
            instance: item.instance,
            position: item.placement.position.as_dvec2(),
        }
    }

    pub(super) fn follow(
        &mut self,
        delta: DVec2,
        inventory: &mut LocalInventory,
    ) -> Result<(), String> {
        self.position += delta;
        let position = self.position.round();
        if !position.cmpge(DVec2::splat(f64::from(i32::MIN))).all()
            || !position.cmple(DVec2::splat(f64::from(i32::MAX))).all()
        {
            return Err("The destination is outside the item coordinate range".into());
        }
        inventory.move_item(self.id, &self.instance, position.as_ivec2())
    }
}

fn item_bounds(view: &GridView, placement: Placement) -> (DVec2, DVec2) {
    // position names the upper-left cell center; layout starts at its outer edge.
    let top_left = placement.position.as_dvec2() - view.center + (view.visible_span - 1.0) * 0.5;
    (top_left, top_left + placement.size.as_dvec2())
}

pub(super) fn pick_item(
    view: &GridView,
    normalized: Vec2,
    entries: Vec<PlacedItem>,
) -> Option<PlacedItem> {
    let point = (normalized.as_dvec2() + 0.5) * view.visible_span;
    entries
        .into_iter()
        .filter(|item| {
            let (min, max) = item_bounds(view, item.placement);
            point.cmpge(min).all() && point.cmplt(max).all()
        })
        .max_by_key(|item| item.id)
}

pub(super) fn render_items(
    control: Res<LocalControl>,
    viewport: Single<(Entity, &GridView)>,
    inventory: LocalInventory,
    mut tiles: Query<(Entity, &ItemTile, &mut Node, &mut ZIndex)>,
    mut last_error: Local<Option<String>>,
    mut commands: Commands,
) {
    if *control != LocalControl::Inventory {
        *last_error = None;
        return;
    }
    let (viewport, view) = *viewport;
    let span = view.visible_span;
    let mut visible = Vec::new();
    match inventory.snapshot() {
        Ok(entries) => {
            *last_error = None;
            for item in entries {
                let (min, max) = item_bounds(view, item.placement);
                if min.cmplt(DVec2::splat(span)).all() && max.cmpgt(DVec2::ZERO).all() {
                    visible.push((item.id, min, item.placement.size.as_dvec2()));
                }
            }
        }
        Err(error) => {
            if last_error.as_ref() != Some(&error) {
                error!("Cannot display player inventory: {error}");
                *last_error = Some(error);
            }
        }
    }
    // Match the picking order when tiles overlap, including after culling and re-entry.
    visible.sort_unstable_by_key(|(id, _, _)| *id);
    let to_percent = |cells: f64| percent((cells / span * 100.0) as f32);
    let mut desired = visible
        .into_iter()
        .enumerate()
        .map(|(index, (id, min, size))| {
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
            (id, (node, ZIndex(layer)))
        })
        .collect::<HashMap<_, _>>();
    for (entity, item, mut node, mut layer) in &mut tiles {
        if let Some((layout, index)) = desired.remove(&item.0) {
            node.set_if_neq(layout);
            layer.set_if_neq(index);
        } else {
            commands.entity(entity).despawn();
        }
    }
    for (id, (node, layer)) in desired {
        commands.spawn((
            ChildOf(viewport),
            ItemTile(id),
            node,
            layer,
            BackgroundColor(DIVIDER),
            BorderColor::all(Color::WHITE),
            Pickable::IGNORE,
        ));
    }
}
