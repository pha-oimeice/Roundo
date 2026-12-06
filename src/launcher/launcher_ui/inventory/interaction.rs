use bevy::{
    camera::RenderTarget,
    math::DVec2,
    picking::{
        hover::HoverMap,
        pointer::{PointerAction, PointerButton, PointerId},
    },
    prelude::*,
    ui::{ComputedUiTargetCamera, UiGlobalTransform},
    window::PrimaryWindow,
};

use super::{
    GridView, InventoryPointer, LocalControl, LocalInventory, Placement,
    items::{ItemDrag, ItemSelection, pick_item},
};
use crate::launcher::{
    config_store::ClientConfigStore, launcher_ui::controls::ControlsState, local_input::Function,
};

pub(super) struct Gesture {
    button: PointerButton,
    action: Action,
}

enum Action {
    Browse {
        inspect: bool,
        selected: Option<ItemSelection>,
        drag: Option<Drag>,
        moved: bool,
    },
    Modify(ItemSelection),
    Draw {
        first: IVec2,
        current: Option<IVec2>,
    },
    SelectArea {
        first: DVec2,
        current: Option<DVec2>,
    },
}

enum Drag {
    Pan,
    Item(ItemDrag),
}

#[derive(Clone, Copy)]
struct GridHit {
    point: DVec2,
    cell: IVec2,
}

pub(super) struct SelectionBox {
    pub(super) min: DVec2,
    pub(super) end: DVec2,
}

impl SelectionBox {
    fn between(first: DVec2, last: DVec2) -> Option<Self> {
        let min = first.min(last);
        let end = first.max(last);
        min.cmplt(end).all().then_some(Self { min, end })
    }

    pub(super) fn intersects(&self, placement: Placement) -> bool {
        let (min, end) = placement.bounds();
        self.min.cmplt(end.as_dvec2()).all() && min.as_dvec2().cmplt(self.end).all()
    }
}

impl Gesture {
    pub(super) fn drawing_rectangle(&self) -> bool {
        matches!(self.action, Action::Draw { .. } | Action::SelectArea { .. })
    }

    pub(super) fn selection_box(&self) -> Option<SelectionBox> {
        match self.action {
            Action::SelectArea {
                first,
                current: Some(current),
            } => SelectionBox::between(first, current),
            _ => None,
        }
    }

    pub(super) fn creation_box(&self) -> Option<Placement> {
        match self.action {
            Action::Draw {
                first,
                current: Some(current),
            } => Placement::between(first, current),
            _ => None,
        }
    }

    fn follow(
        &mut self,
        view: &mut GridView,
        inventory: &mut LocalInventory,
        delta: DVec2,
        hit: Option<GridHit>,
    ) -> Result<(), String> {
        match &mut self.action {
            Action::Browse { drag, moved, .. } if delta != DVec2::ZERO => match drag {
                Some(Drag::Pan) => {
                    view.center -= delta;
                    *moved = true;
                }
                Some(Drag::Item(item)) => *moved |= item.follow(delta, inventory)?,
                None => {}
            },
            Action::Draw { current, .. } => *current = hit.map(|hit| hit.cell),
            Action::SelectArea { current, .. } => *current = hit.map(|hit| hit.point),
            _ => {}
        }
        Ok(())
    }

    fn finish(
        self,
        view: &mut GridView,
        inventory: &mut LocalInventory,
        hit: GridHit,
    ) -> Result<(), String> {
        match self.action {
            Action::Draw { first, .. } => {
                let placement = Placement::between(first, hit.cell)
                    .ok_or_else(|| "The selection exceeds the item coordinate range".to_owned())?;
                inventory.create_item(placement)?;
            }
            Action::SelectArea { first, .. } => {
                if let Some(area) = SelectionBox::between(first, hit.point) {
                    view.selected = inventory
                        .snapshot()?
                        .into_iter()
                        .filter(|item| area.intersects(item.placement))
                        .map(|item| (item.id, item.instance))
                        .collect();
                } else {
                    view.selected.clear();
                }
                view.inspect = None;
            }
            Action::Modify(selected) => {
                if pick_item(hit.cell, &inventory.snapshot()?)
                    .is_some_and(|item| selected.matches(item))
                {
                    view.modify = Some(selected);
                }
            }
            Action::Browse {
                inspect: true,
                selected,
                moved: false,
                ..
            } => {
                view.inspect = match selected {
                    Some(selected)
                        if pick_item(hit.cell, &inventory.snapshot()?)
                            .is_some_and(|item| selected.matches(item)) =>
                    {
                        Some(selected)
                    }
                    _ => None,
                };
                view.selected.clear();
            }
            _ => {}
        }
        Ok(())
    }
}

pub(super) fn route_pointer(
    control: Res<LocalControl>,
    controls: Res<ControlsState>,
    config: Res<ClientConfigStore>,
    hover: Res<HoverMap>,
    window: Single<(Entity, &Window), With<PrimaryWindow>>,
    viewport: Single<(
        Entity,
        &ComputedNode,
        &UiGlobalTransform,
        &ComputedUiTargetCamera,
        &mut GridView,
    )>,
    cameras: Query<(&Camera, &RenderTarget)>,
    mut pointer: ResMut<InventoryPointer>,
    mut inventory: LocalInventory,
) {
    let (entity, node, transform, ui_camera, mut view) = viewport.into_inner();
    let (window_entity, window) = *window;
    if !control.inventory_open()
        || controls.capture.is_some()
        || !window.focused
        || window.cursor_position().is_none()
        || view.modify.is_some()
    {
        if view.gesture.is_some() {
            view.gesture = None;
        }
        return;
    }
    if pointer.inputs.is_empty() {
        return;
    }
    let viewport_geometry = ui_camera
        .get()
        .and_then(|entity| cameras.get(entity).ok())
        .filter(|(camera, _)| camera.is_active && node.size().min_element() > 0.0)
        .and_then(|(camera, target)| {
            Some((
                camera.physical_viewport_rect()?,
                target.normalize(Some(window_entity))?,
                camera.target_scaling_factor().unwrap_or(1.0),
            ))
        });
    let Some((camera_viewport, target, scale)) = viewport_geometry else {
        if view.gesture.is_some() {
            view.gesture = None;
        }
        return;
    };
    let inverse = transform.inverse();
    let hovered = hover
        .0
        .get(&PointerId::Mouse)
        .is_some_and(|hits| hits.contains_key(&entity));
    let InventoryPointer {
        inputs,
        secondary_claimed,
    } = &mut *pointer;
    for input in inputs.drain(..) {
        if input.location.target != target || view.modify.is_some() {
            continue;
        }
        let point = inverse
            .transform_point2(input.location.position * scale - camera_viewport.min.as_vec2())
            / node.size();
        let inside = point.cmpge(Vec2::splat(-0.5)).all() && point.cmplt(Vec2::splat(0.5)).all();
        let hit = (inside && hovered)
            .then(|| grid_hit(&view, point))
            .flatten();
        let result = match input.action {
            PointerAction::Press(button) if inside && hovered => {
                let bound = |function: Function| {
                    function.matches_inventory_button(config.settings(), button)
                };
                let context = bound(Function::InventoryContext);
                let inspect = bound(Function::InventoryInspect);
                let move_item = bound(Function::InventoryMoveItem);
                let pan = bound(Function::InventoryPan);
                if !(context || inspect || move_item || pan) {
                    continue;
                }
                if button == PointerButton::Secondary {
                    *secondary_claimed = true;
                }
                if view.gesture.is_some() {
                    continue;
                }
                view.notice = None;
                begin(
                    button,
                    context,
                    inspect,
                    move_item,
                    pan,
                    hit,
                    &view,
                    &mut inventory,
                )
                .map(|gesture| view.gesture = gesture)
            }
            PointerAction::Move { delta } => {
                let Some(mut gesture) = view.gesture.take() else {
                    continue;
                };
                if !delta.is_finite() {
                    continue;
                }
                let delta = (inverse.transform_vector2(delta * scale) / node.size()).as_dvec2()
                    * view.visible_span;
                let result = gesture.follow(&mut view, &mut inventory, delta, hit);
                if result.is_ok() {
                    view.gesture = Some(gesture);
                }
                result
            }
            PointerAction::Release(button)
                if view
                    .gesture
                    .as_ref()
                    .is_some_and(|gesture| gesture.button == button) =>
            {
                let gesture = view.gesture.take().expect("matched inventory gesture");
                hit.map_or(Ok(()), |hit| gesture.finish(&mut view, &mut inventory, hit))
            }
            PointerAction::Cancel => {
                view.gesture = None;
                Ok(())
            }
            _ => continue,
        };
        if let Err(error) = result {
            warn!("Inventory interaction rejected: {error}");
            view.notice = Some(error);
        }
    }
}

fn begin(
    button: PointerButton,
    context: bool,
    inspect: bool,
    move_item: bool,
    pan: bool,
    hit: Option<GridHit>,
    view: &GridView,
    inventory: &mut LocalInventory,
) -> Result<Option<Gesture>, String> {
    let cell = hit.map(|hit| hit.cell);
    let entries = (cell.is_some() && (context || inspect || move_item))
        .then(|| inventory.snapshot())
        .transpose()?;
    let occupied = cell
        .zip(entries.as_deref())
        .and_then(|(cell, entries)| pick_item(cell, entries));
    let action = if context {
        let first =
            cell.ok_or_else(|| "The cursor is outside the item coordinate range".to_owned())?;
        match occupied {
            Some(item) => Action::Modify(ItemSelection::from(item)),
            None => Action::Draw {
                first,
                current: Some(first),
            },
        }
    } else if inspect
        && occupied.is_none()
        && let Some(hit) = hit
    {
        Action::SelectArea {
            first: hit.point,
            current: Some(hit.point),
        }
    } else {
        let drag = occupied
            .filter(|_| move_item)
            .map(|item| Drag::Item(ItemDrag::begin(item, &view.selected)))
            .or_else(|| pan.then_some(Drag::Pan));
        if drag.is_none() && !inspect {
            return Ok(None);
        }
        Action::Browse {
            inspect,
            selected: occupied.filter(|_| inspect).map(ItemSelection::from),
            drag,
            moved: false,
        }
    };
    Ok(Some(Gesture { button, action }))
}

fn grid_hit(view: &GridView, normalized: Vec2) -> Option<GridHit> {
    // Use edge coordinates, where a cell's upper-left corner is an integer.
    let point = normalized.as_dvec2() * view.visible_span + view.center + 0.5;
    let cell = point.floor();
    (cell.cmpge(DVec2::splat(f64::from(i32::MIN))).all()
        && cell.cmple(DVec2::splat(f64::from(i32::MAX))).all())
    .then(|| GridHit {
        point,
        cell: cell.as_ivec2(),
    })
}
