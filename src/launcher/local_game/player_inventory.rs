use std::{collections::HashMap, num::NonZeroUsize};

use bevy::{
    ecs::system::{SystemParam, SystemState},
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
    let count = NonZeroUsize::new(DUMMY_PLACEMENTS.len()).expect("local join has dummy items");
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
        let grants = publisher
            .publish_held_instance(&mut inventories, handle, id, schema, placement)
            .map_err(|err| err.to_string())?;
        inventory.grants.insert(id, grants);
        Ok(())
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
    owned: Query<'w, 's, &'static PlayerInventory>,
    inventories: Inventories<'w, 's>,
    items: ItemWrites<'w, 's>,
    placement: Res<'w, PlacementSchema>,
}

impl LocalInventory<'_, '_> {
    fn active(&self) -> Result<&PlayerInventory, String> {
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
        Ok(inventory)
    }

    pub(in crate::launcher) fn snapshot(&self) -> Result<Vec<PlacedItem>, String> {
        let inventory = self.active()?;
        self.inventories
            .items(inventory.handle)
            .map_err(|err| err.to_string())?
            .into_iter()
            .map(|id| {
                let (read, _) = inventory
                    .grants
                    .get(&id)
                    .ok_or_else(|| format!("Inventory item {id:?} has no read grant"))?;
                let placement = self
                    .items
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

    pub(in crate::launcher) fn move_item(
        &mut self,
        id: ItemId,
        instance: &ItemInstanceId,
        position: IVec2,
    ) -> Result<(), String> {
        let inventory = self.active()?;
        if self.inventories.holder(id).map_err(|err| err.to_string())? != Some(inventory.handle) {
            return Err("The item is no longer in the local Player's inventory".into());
        }
        let (read, modify) = inventory
            .grants
            .get(&id)
            .filter(|(read, modify)| {
                read.instance_id() == instance && modify.instance_id() == instance
            })
            .ok_or_else(|| "The item instance or its move grant is no longer current".to_owned())?;
        let mut placement = self
            .items
            .with_specialized(self.placement.0, id, read, |value| *value)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| "The exact item has no grid placement".to_owned())?;
        if placement.position != position {
            placement.position = position;
            let modify = modify.clone();
            self.items
                .set_specialized(self.placement.0, id, &modify, placement)
                .map_err(|err| err.to_string())?;
        }
        Ok(())
    }
}
