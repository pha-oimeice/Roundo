use std::{collections::HashMap, num::NonZeroUsize};

use bevy::{
    ecs::system::{SystemParam, SystemState},
    math::I64Vec2,
    prelude::*,
};
use roundo_contracts::PlayerId;
use roundo_infrastructure::user_config::ConfigDirectory;
use roundo_inventory::{Inventories, InventoryHandle, ItemId};
use roundo_items::{
    ItemData, ItemDataBuilder, ItemDataKey, ItemDefinitions, ItemIdRange, ItemInstanceId,
    ItemIssuer, ItemLifecycle, ItemModifyAccess, ItemPublisher, ItemReadAccess, ItemRuntimeSetup,
    ItemSchema, ItemWrites, SpecializedShape, install_items,
};
use roundo_player::PlayerRegistry;

use super::LocalPlayer;

#[derive(Clone, Copy)]
pub(in crate::launcher) struct Placement {
    pub(crate) position: IVec2,
    pub(crate) size: UVec2,
}

impl Placement {
    /// Integer outer edges in grid space: inclusive minimum and exclusive end.
    pub(in crate::launcher) fn bounds(self) -> (I64Vec2, I64Vec2) {
        let min = self.position.as_i64vec2();
        (min, min + self.size.as_i64vec2())
    }

    pub(in crate::launcher) fn contains(self, cell: IVec2) -> bool {
        let (min, end) = self.bounds();
        let cell = cell.as_i64vec2();
        cell.cmpge(min).all() && cell.cmplt(end).all()
    }

    fn overlaps(self, other: Self) -> bool {
        let (min, end) = self.bounds();
        let (other_min, other_end) = other.bounds();
        min.cmplt(other_end).all() && other_min.cmplt(end).all()
    }

    pub(in crate::launcher) fn between(first: IVec2, last: IVec2) -> Option<Self> {
        let size = (first.as_i64vec2() - last.as_i64vec2()).abs();
        Some(Self {
            position: first.min(last),
            size: UVec2::new(
                u32::try_from(size.x + 1).ok()?,
                u32::try_from(size.y + 1).ok()?,
            ),
        })
    }

    pub(in crate::launcher) fn validate_creation(
        self,
        occupied: &[PlacedItem],
    ) -> Result<(), &'static str> {
        // New items are limited by the selection rule, not the general Placement schema.
        const MAX_SIDE: u32 = 5;
        if !self.size.cmpgt(UVec2::ZERO).all() || !self.size.cmple(UVec2::splat(MAX_SIDE)).all() {
            return Err("New items must be between 1 and 5 cells on each axis.");
        }
        let (_, end) = self.bounds();
        if end.cmpgt(I64Vec2::splat(i64::from(i32::MAX) + 1)).any() {
            return Err("The selection exceeds the item coordinate range.");
        }
        if occupied.iter().any(|item| self.overlaps(item.placement)) {
            return Err("The selection contains occupied cells.");
        }
        Ok(())
    }
}

impl roundo_items::__private::Sealed for Placement {}

impl ItemData for Placement {
    type Shape = SpecializedShape;
    const KEY: ItemDataKey = ItemDataKey::from_source("roundo.inventory.placement.v1");

    fn validate(&self) -> bool {
        self.size.cmpgt(UVec2::ZERO).all()
    }
}

// Initial instance data for local joins, not item definitions or item types.
const DUMMY_PLACEMENTS: [Placement; 2] = [
    Placement {
        position: IVec2::new(-4, -2),
        size: UVec2::splat(3),
    },
    Placement {
        position: IVec2::new(2, 1),
        size: UVec2::splat(2),
    },
];

#[derive(Resource)]
struct PlacementSchema(ItemSchema<Placement>);

#[derive(Component)]
struct PlayerInventory {
    handle: InventoryHandle,
    grants: HashMap<ItemId, (ItemReadAccess, ItemModifyAccess)>,
}

impl PlayerInventory {
    fn publish(
        &mut self,
        inventories: &mut Inventories,
        publisher: &mut ItemPublisher,
        schema: ItemSchema<Placement>,
        id: ItemId,
        placement: Placement,
    ) -> Result<(), String> {
        let grants = publisher
            .publish_held_instance(inventories, self.handle, id, schema, placement)
            .map_err(|err| err.to_string())?;
        self.grants.insert(id, grants);
        Ok(())
    }
}

pub(super) fn install_player_items(app: &mut App) {
    let mut builder = ItemDataBuilder::try_new().expect("allocate the local item catalogue");
    let placement = builder
        .register::<Placement>()
        .expect("register the placement source");
    let setup = ItemRuntimeSetup::try_new(ItemDefinitions::empty(), builder)
        .expect("prepare the local item runtime");
    install_items(app, setup).expect("install the local item runtime");
    app.insert_resource(PlacementSchema(placement));
}

pub(super) fn reserve_dummy_ids() -> Result<ItemIssuer, String> {
    reserve_ids(NonZeroUsize::new(DUMMY_PLACEMENTS.len()).expect("local join has dummy items"))
}

fn reserve_ids(count: NonZeroUsize) -> Result<ItemIssuer, String> {
    let (first, last) = ConfigDirectory::executable().reserve_item_ids(count)?;
    let range = ItemIdRange::try_new(first, last).map_err(|err| err.to_string())?;
    ItemIssuer::claim_host_reserved(range).map_err(|err| err.to_string())
}

pub(super) fn create_player_inventory(
    world: &mut World,
    player: PlayerId,
    entity: Entity,
    mut issuer: ItemIssuer,
) -> Result<(), String> {
    let schema = world.resource::<PlacementSchema>().0;
    let mut state = SystemState::<(Inventories, ItemPublisher)>::new(world);
    let (mut inventories, mut publisher) = state.get_mut(world).map_err(|err| err.to_string())?;
    let owner = inventories
        .bind_player(player)
        .map_err(|err| err.to_string())?;
    let handle = inventories.create(owner).map_err(|err| err.to_string())?;
    let mut inventory = PlayerInventory {
        handle,
        grants: HashMap::new(),
    };
    let result = DUMMY_PLACEMENTS.into_iter().try_for_each(|placement| {
        let id = issuer.issue().map_err(|err| err.to_string())?;
        inventory.publish(&mut inventories, &mut publisher, schema, id, placement)
    });
    if result.is_ok() {
        world.entity_mut(entity).insert(inventory);
    } else {
        retire(world, inventory);
    }
    result
}

pub(super) fn retire_player_inventory(world: &mut World, entity: Entity) {
    let inventory = world
        .entity_mut(entity)
        .take::<PlayerInventory>()
        .expect("the local player has an inventory until logout");
    retire(world, inventory);
}

fn retire(world: &mut World, inventory: PlayerInventory) {
    let mut state = SystemState::<ItemLifecycle>::new(world);
    let mut lifecycle = state
        .get_mut(world)
        .expect("local item lifecycle is installed");
    for (item, (read, _)) in inventory.grants {
        lifecycle
            .destroy(item, read.instance_id())
            .expect("retire the exact local item");
    }
    let mut state = SystemState::<Inventories>::new(world);
    let mut inventories = state.get_mut(world).expect("local inventory is installed");
    inventories
        .remove(inventory.handle)
        .expect("retire the local player's inventory");
}

pub(in crate::launcher) struct PlacedItem {
    pub(crate) id: ItemId,
    pub(crate) instance: ItemInstanceId,
    pub(crate) placement: Placement,
}

#[derive(SystemParam)]
pub(in crate::launcher) struct LocalInventory<'w, 's> {
    player: Res<'w, LocalPlayer>,
    registry: Res<'w, PlayerRegistry>,
    owned: Query<'w, 's, &'static mut PlayerInventory>,
    inventories: Inventories<'w, 's>,
    items: ParamSet<'w, 's, (ItemWrites<'w, 's>, ItemPublisher<'w, 's>)>,
    placement: Res<'w, PlacementSchema>,
}

impl LocalInventory<'_, '_> {
    fn active(&self) -> Result<(Entity, InventoryHandle), String> {
        let entity = self
            .registry
            .player_entity(self.player.id)
            .ok_or_else(|| "The local Player is no longer registered".to_owned())?;
        let inventory = self.owned.get(entity).map_err(|err| err.to_string())?;
        let owner = self
            .inventories
            .bind_player(self.player.id)
            .map_err(|err| err.to_string())?;
        if self
            .inventories
            .owner(inventory.handle)
            .map_err(|err| err.to_string())?
            != owner
        {
            return Err("The inventory is not owned by the local Player".into());
        }
        Ok((entity, inventory.handle))
    }

    pub(in crate::launcher) fn snapshot(&mut self) -> Result<Vec<PlacedItem>, String> {
        let (entity, handle) = self.active()?;
        self.snapshot_for(entity, handle)
    }

    fn snapshot_for(
        &mut self,
        entity: Entity,
        handle: InventoryHandle,
    ) -> Result<Vec<PlacedItem>, String> {
        let inventory = self.owned.get(entity).map_err(|err| err.to_string())?;
        let items = self.items.p0();
        self.inventories
            .items(handle)
            .map_err(|err| err.to_string())?
            .into_iter()
            .map(|id| {
                let (read, _) = inventory
                    .grants
                    .get(&id)
                    .ok_or_else(|| format!("Inventory item {id:?} has no read grant"))?;
                let placement = items
                    .with_specialized(self.placement.0, id, read, |value| *value)
                    .map_err(|err| err.to_string())?
                    .ok_or_else(|| format!("Inventory item {id:?} has no grid placement"))?;
                Ok(PlacedItem {
                    id,
                    instance: read.instance_id().clone(),
                    placement,
                })
            })
            .collect()
    }

    /// Rechecks occupancy before reserving and publishing a real held item.
    pub(in crate::launcher) fn create_item(&mut self, placement: Placement) -> Result<(), String> {
        let (entity, handle) = self.active()?;
        placement.validate_creation(&self.snapshot_for(entity, handle)?)?;
        let mut inventory = self.owned.get_mut(entity).map_err(|err| err.to_string())?;
        let id = reserve_ids(NonZeroUsize::MIN)?
            .issue()
            .map_err(|err| err.to_string())?;
        inventory.publish(
            &mut self.inventories,
            &mut self.items.p1(),
            self.placement.0,
            id,
            placement,
        )
    }

    /// Translates the exact held instances together, or leaves all positions unchanged.
    pub(in crate::launcher) fn move_items(
        &mut self,
        members: &HashMap<ItemId, ItemInstanceId>,
        delta: I64Vec2,
    ) -> Result<(), String> {
        let (entity, handle) = self.active()?;
        let inventory = self.owned.get(entity).map_err(|err| err.to_string())?;
        let mut items = self.items.p0();
        let schema = self.placement.0;
        let mut updates = HashMap::with_capacity(members.len());
        let coordinate = |current: i32, delta: i64| {
            i64::from(current)
                .checked_add(delta)
                .and_then(|position| i32::try_from(position).ok())
                .ok_or_else(|| {
                    "An item destination is outside the grid coordinate range".to_owned()
                })
        };
        for (&id, instance) in members {
            if self.inventories.holder(id).map_err(|err| err.to_string())? != Some(handle) {
                return Err("An item is no longer in the local Player's inventory".into());
            }
            let (read, modify) = inventory
                .grants
                .get(&id)
                .filter(|(read, modify)| {
                    read.instance_id() == instance && modify.instance_id() == instance
                })
                .ok_or_else(|| {
                    "An item instance or its move grant is no longer current".to_owned()
                })?;
            let mut placement = items
                .with_specialized(schema, id, read, |value| *value)
                .map_err(|err| err.to_string())?
                .ok_or_else(|| "An exact item has no grid placement".to_owned())?;
            placement.position = IVec2::new(
                coordinate(placement.position.x, delta.x)?,
                coordinate(placement.position.y, delta.y)?,
            );
            updates.insert(id, (modify, placement));
        }
        items
            .set_specialized_batch(schema, updates)
            .map_err(|err| err.to_string())
    }
}
