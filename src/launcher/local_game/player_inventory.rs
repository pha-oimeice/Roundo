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
    ItemIssuer, ItemLifecycle, ItemModifyAccess, ItemPublisher, ItemReadAccess, ItemReads,
    ItemRuntimeSetup, ItemSchema, ItemWrites, SpecializedShape, install_items,
};
use roundo_player::PlayerRegistry;
use roundo_space::{DimensionProjection, Space};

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

    pub(in crate::launcher) fn translated(self, delta: I64Vec2) -> Option<Self> {
        let position = self.position.as_i64vec2().checked_add(delta)?;
        Some(Self {
            position: IVec2::new(
                i32::try_from(position.x).ok()?,
                i32::try_from(position.y).ok()?,
            ),
            ..self
        })
    }

    fn overlaps(self, other: Self) -> bool {
        let (min, end) = self.bounds();
        let (other_min, other_end) = other.bounds();
        min.cmplt(other_end).all() && other_min.cmplt(end).all()
    }
}

#[derive(Clone)]
struct InventoryItem {
    placement: Placement,
    projection: DimensionProjection,
}

impl roundo_items::__private::Sealed for InventoryItem {}

impl ItemData for InventoryItem {
    type Shape = SpecializedShape;
    const KEY: ItemDataKey = ItemDataKey::from_source("roundo.inventory.projected-item.v1");

    fn validate(&self) -> bool {
        self.projection.atom_dimensions == 0 && self.placement.size.cmpgt(UVec2::ZERO).all()
    }
}

// Initial instance data for local joins: (inventory footprint, inner dimension count).
const DUMMY_ITEMS: [(Placement, usize); 2] = [
    (
        Placement {
            position: IVec2::new(-4, -2),
            size: UVec2::splat(3),
        },
        4,
    ),
    (
        Placement {
            position: IVec2::new(2, 1),
            size: UVec2::splat(2),
        },
        3,
    ),
];
const DUMMY_SPACE_EDGE: i64 = 8;

#[derive(Resource)]
struct InventoryItemSchema(ItemSchema<InventoryItem>);

#[derive(Component)]
struct PlayerInventory {
    handle: InventoryHandle,
    grants: HashMap<ItemId, (ItemReadAccess, ItemModifyAccess)>,
}

pub(super) fn install_player_items(app: &mut App) {
    let mut builder = ItemDataBuilder::try_new().expect("allocate the local item catalogue");
    let schema = builder
        .register::<InventoryItem>()
        .expect("register projected inventory items");
    let setup = ItemRuntimeSetup::try_new(ItemDefinitions::empty(), builder)
        .expect("prepare the local item runtime");
    install_items(app, setup).expect("install the local item runtime");
    app.insert_resource(InventoryItemSchema(schema));
}

pub(super) fn reserve_dummy_ids() -> Result<ItemIssuer, String> {
    let count = NonZeroUsize::new(DUMMY_ITEMS.len()).expect("local join has dummy items");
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
    let schema = world.resource::<InventoryItemSchema>().0;
    let mut state = SystemState::<(Inventories, ItemPublisher)>::new(world);
    let (mut inventories, _) = state.get_mut(world).map_err(|err| err.to_string())?;
    let owner = inventories
        .bind_player(player)
        .map_err(|err| err.to_string())?;
    let handle = inventories.create(owner).map_err(|err| err.to_string())?;
    let mut inventory = PlayerInventory {
        handle,
        grants: HashMap::new(),
    };
    let result = DUMMY_ITEMS
        .into_iter()
        .try_for_each(|(placement, dimensions)| {
            let id = issuer.issue().map_err(|err| err.to_string())?;
            let space =
                Space::spawn(world, dimensions, DUMMY_SPACE_EDGE).map_err(|err| err.to_string())?;
            let published = (|| {
                let projection = space.project(world, 0).map_err(|err| err.to_string())?;
                let (mut inventories, mut publisher) =
                    state.get_mut(world).map_err(|err| err.to_string())?;
                publisher
                    .publish_held_instance(
                        &mut inventories,
                        handle,
                        id,
                        schema,
                        InventoryItem {
                            placement,
                            projection,
                        },
                    )
                    .map_err(|err| err.to_string())
            })();
            match published {
                Ok(grants) => {
                    inventory.grants.insert(id, grants);
                    Ok(())
                }
                Err(error) => {
                    space
                        .destroy(world)
                        .expect("unpublished item space is still live");
                    Err(error)
                }
            }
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
    let schema = world.resource::<InventoryItemSchema>().0;
    let mut reader = SystemState::<ItemReads>::new(world);
    let mut lifecycle = SystemState::<ItemLifecycle>::new(world);
    for (item, (read, _)) in inventory.grants {
        let space = reader
            .get(world)
            .expect("local item runtime is installed")
            .with_specialized(schema, item, &read, |value| value.projection.space.clone())
            .expect("read the exact local item")
            .expect("local item has a projected space");
        lifecycle
            .get_mut(world)
            .expect("local item lifecycle is installed")
            .destroy(item, read.instance_id())
            .expect("retire the exact local item");
        space.destroy(world).expect("retire the exact item's space");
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
    owned: Query<'w, 's, &'static PlayerInventory>,
    inventories: Inventories<'w, 's>,
    items: ItemWrites<'w, 's>,
    schema: Res<'w, InventoryItemSchema>,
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

    fn read_item<R>(
        &self,
        id: ItemId,
        read: &ItemReadAccess,
        read_data: impl FnOnce(&InventoryItem) -> R,
    ) -> Result<R, String> {
        self.items
            .with_specialized(self.schema.0, id, read, read_data)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| format!("Inventory item {id:?} has no projected item data"))
    }

    pub(in crate::launcher) fn snapshot(&self) -> Result<Vec<PlacedItem>, String> {
        let (entity, handle) = self.active()?;
        let inventory = self.owned.get(entity).map_err(|err| err.to_string())?;
        self.inventories
            .items(handle)
            .map_err(|err| err.to_string())?
            .into_iter()
            .map(|id| {
                let (read, _) = inventory
                    .grants
                    .get(&id)
                    .ok_or_else(|| format!("Inventory item {id:?} has no read grant"))?;
                Ok(PlacedItem {
                    id,
                    instance: read.instance_id().clone(),
                    placement: self.read_item(id, read, |item| item.placement)?,
                })
            })
            .collect()
    }

    /// Resolves the current held instance, not a replacement with the same ItemId.
    pub(super) fn item_space(
        &self,
        id: ItemId,
        expected: &ItemInstanceId,
    ) -> Result<Space, String> {
        let (entity, handle) = self.active()?;
        if self.inventories.holder(id).map_err(|err| err.to_string())? != Some(handle) {
            return Err("The item is no longer in the local Player's inventory".into());
        }
        let inventory = self.owned.get(entity).map_err(|err| err.to_string())?;
        let (read, _) = inventory
            .grants
            .get(&id)
            .filter(|(read, _)| read.instance_id() == expected)
            .ok_or_else(|| "The selected item instance is no longer current".to_owned())?;
        self.read_item(id, read, |item| item.projection.space.clone())
    }

    /// Translates the exact held instances together, or leaves all positions unchanged.
    pub(in crate::launcher) fn move_items(
        &mut self,
        members: &HashMap<ItemId, ItemInstanceId>,
        delta: I64Vec2,
    ) -> Result<(), String> {
        if members.is_empty() || delta == I64Vec2::ZERO {
            return Ok(());
        }
        let (entity, handle) = self.active()?;
        let inventory = self.owned.get(entity).map_err(|err| err.to_string())?;
        let mut updates = HashMap::with_capacity(members.len());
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
            let mut item = self.read_item(id, read, InventoryItem::clone)?;
            item.placement = item.placement.translated(delta).ok_or_else(|| {
                "An item destination is outside the grid coordinate range".to_owned()
            })?;
            updates.insert(id, (modify, item));
        }
        // A shared translation preserves separation within the moving group.
        // Only its destinations can newly intersect stationary items.
        for id in self
            .inventories
            .items(handle)
            .map_err(|err| err.to_string())?
        {
            if updates.contains_key(&id) {
                continue;
            }
            let (read, _) = inventory
                .grants
                .get(&id)
                .ok_or_else(|| format!("Inventory item {id:?} has no read grant"))?;
            let stationary = self.read_item(id, read, |item| item.placement)?;
            if updates
                .values()
                .any(|(_, target)| target.placement.overlaps(stationary))
            {
                return Err("An item destination overlaps another inventory item".into());
            }
        }
        self.items
            .set_specialized_batch(self.schema.0, updates)
            .map_err(|err| err.to_string())
    }
}
