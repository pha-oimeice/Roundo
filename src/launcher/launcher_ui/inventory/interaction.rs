use bevy::{
    camera::RenderTarget,
    math::DVec2,
    picking::{
        hover::HoverMap,
        pointer::{PointerAction, PointerButton, PointerId, PointerLocation, PointerMap},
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
    pub(super) fn selecting_area(&self) -> bool {
        matches!(self.action, Action::SelectArea { .. })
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

    pub(super) fn active_item_drag(&self) -> Option<&ItemDrag> {
        match &self.action {
            Action::Browse {
                drag: Some(Drag::Item(item)),
                moved: true,
                ..
            } => Some(item),
            _ => None,
        }
    }

    fn follow(&mut self, view: &mut GridView, delta: DVec2, pointer: Vec2, hit: Option<GridHit>) {
        match &mut self.action {
            Action::Browse { drag, moved, .. } => match drag {
                Some(Drag::Pan) if delta != DVec2::ZERO => {
                    view.center -= delta;
                    *moved = true;
                }
                Some(Drag::Item(item)) if item.pointer != pointer => {
                    item.pointer = pointer;
                    *moved = true;
                }
                _ => {}
            },
            Action::SelectArea { current, .. } => *current = hit.map(|hit| hit.point),
            _ => {}
        }
    }

    fn finish(
        self,
        view: &mut GridView,
        inventory: &mut LocalInventory,
        pointer: Vec2,
        hit: Option<GridHit>,
    ) -> Result<(), String> {
        if let Action::Browse {
            drag: Some(Drag::Item(item)),
            moved,
            ..
        } = &self.action
            && (*moved || item.pointer != pointer)
        {
            let hit =
                hit.ok_or_else(|| "Drop items on a valid inventory grid position".to_owned())?;
            return item.drop_at(hit.point, inventory);
        }
        let Some(hit) = hit else { return Ok(()) };
        match self.action {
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
    pointer_map: Res<PointerMap>,
    locations: Query<&PointerLocation>,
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
        view.hover_position = None;
        if view.gesture.is_some() {
            view.gesture = None;
        }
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
        view.hover_position = None;
        if view.gesture.is_some() {
            view.gesture = None;
        }
        return;
    };
    let inverse = transform.inverse();
    let viewport_point = |position: Vec2| {
        inverse.transform_point2(position * scale - camera_viewport.min.as_vec2()) / node.size()
    };
    let hovered = hover
        .0
        .get(&PointerId::Mouse)
        .is_some_and(|hits| hits.contains_key(&entity));
    // Sample the live pointer even when it hasn't moved. Rendering resolves it
    // against the latest pan, zoom and inventory snapshot.
    let hover_position = pointer_map
        .get_entity(PointerId::Mouse)
        .filter(|_| hovered)
        .and_then(|mouse| locations.get(mouse).ok())
        .and_then(PointerLocation::location)
        .filter(|location| location.target == target)
        .map(|location| viewport_point(location.position))
        .filter(|&point| inside_viewport(point));
    if view.hover_position != hover_position {
        view.hover_position = hover_position;
    }
    let InventoryPointer {
        inputs,
        secondary_claimed,
    } = &mut *pointer;
    for input in inputs.drain(..) {
        if input.location.target != target || view.modify.is_some() {
            continue;
        }
        let point = viewport_point(input.location.position);
        let inside = inside_viewport(point);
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
                    button, context, inspect, move_item, pan, point, hit, &view, &inventory,
                )
                .map(|gesture| view.gesture = gesture)
            }
            PointerAction::Move { delta } => {
                if !point.is_finite() || !delta.is_finite() {
                    continue;
                }
                let Some(mut gesture) = view.gesture.take() else {
                    continue;
                };
                let delta = (inverse.transform_vector2(delta * scale) / node.size()).as_dvec2()
                    * view.visible_span;
                gesture.follow(&mut view, delta, point, hit);
                view.gesture = Some(gesture);
                Ok(())
            }
            PointerAction::Release(button)
                if view
                    .gesture
                    .as_ref()
                    .is_some_and(|gesture| gesture.button == button) =>
            {
                let gesture = view.gesture.take().expect("matched inventory gesture");
                gesture.finish(&mut view, &mut inventory, point, hit)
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
    pointer: Vec2,
    hit: Option<GridHit>,
    view: &GridView,
    inventory: &LocalInventory,
) -> Result<Option<Gesture>, String> {
    let cell = hit.map(|hit| hit.cell);
    let entries = (cell.is_some() && (context || inspect || move_item))
        .then(|| inventory.snapshot())
        .transpose()?;
    let occupied = cell
        .zip(entries.as_deref())
        .and_then(|(cell, entries)| pick_item(cell, entries));
    let action = if context {
        let Some(item) = occupied else {
            return Ok(None);
        };
        Action::Modify(ItemSelection::from(item))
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
            .zip(hit)
            .filter(|_| move_item)
            .map(|(item, hit)| {
                Drag::Item(ItemDrag::begin(item, &view.selected, hit.point, pointer))
            })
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

pub(super) fn hovered_cell(view: &GridView) -> Option<IVec2> {
    grid_hit(view, view.hover_position?).map(|hit| hit.cell)
}

fn inside_viewport(point: Vec2) -> bool {
    point.cmpge(Vec2::splat(-0.5)).all() && point.cmplt(Vec2::splat(0.5)).all()
}

fn grid_hit(view: &GridView, normalized: Vec2) -> Option<GridHit> {
    let point = view.grid_point(normalized);
    let cell = point.floor();
    (cell.cmpge(DVec2::splat(f64::from(i32::MIN))).all()
        && cell.cmple(DVec2::splat(f64::from(i32::MAX))).all())
    .then(|| GridHit {
        point,
        cell: cell.as_ivec2(),
    })
}
