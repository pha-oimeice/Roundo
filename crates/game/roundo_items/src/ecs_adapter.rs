//! Scheduler-visible item storage and trusted host publication.

use crate::{
    DeclaredItemData, ItemAccessError, ItemDataStore, ItemDefinitions, ItemDestructionError,
    ItemInstallError, ItemInstanceId, ItemModifyAccess, ItemPublicationError, ItemReadAccess,
    ItemRuntimeSetup, ItemSchema, SpecializedData, access::ItemAccessTarget,
};
use bevy::{
    ecs::{system::SystemParam, world::WorldId},
    prelude::*,
};
use roundo_infrastructure::dsa::data_structure::resource_access::{
    AccessError, Owner, ResourceAccessManager, Shared,
};
use roundo_infrastructure::mod_manager::ResourceName;
use roundo_inventory::{Inventories, InventoryError, InventoryHandle, ItemId};
use std::collections::HashMap;

#[derive(Resource)]
struct ItemRuntimeData {
    world: WorldId,
    definitions: ItemDefinitions,
    store: ItemDataStore,
    declared_schema: ItemSchema<DeclaredItemData>,
}

#[derive(Resource)]
struct ItemRuntimeAuthority {
    world: WorldId,
    manager: ResourceAccessManager<Shared>,
    owners: HashMap<ItemId, Owner<ItemAccessTarget, Shared>>,
}

/// Installs empty item capabilities without issuing identities or grants.
///
/// Either existing runtime resource causes rejection without replacement. This
/// adds no gameplay entities or systems and provides no uninstall/reset API.
pub fn install_items(app: &mut App, setup: ItemRuntimeSetup) -> Result<(), ItemInstallError> {
    install_with_manager(app, setup, ResourceAccessManager::shared())
}

fn install_with_manager(
    app: &mut App,
    setup: ItemRuntimeSetup,
    manager: ResourceAccessManager<Shared>,
) -> Result<(), ItemInstallError> {
    if app.world().contains_resource::<ItemRuntimeData>()
        || app.world().contains_resource::<ItemRuntimeAuthority>()
    {
        return Err(ItemInstallError::AlreadyInstalled);
    }
    let (definitions, store, declared_schema) = setup.into_parts();
    let world = app.world().id();
    let data = ItemRuntimeData {
        world,
        definitions,
        store,
        declared_schema,
    };
    let authority = ItemRuntimeAuthority {
        world,
        manager,
        owners: HashMap::new(),
    };
    app.insert_resource(data).insert_resource(authority);
    Ok(())
}

/// Trusted host capability for publishing native data and an authorization target.
///
/// This is not a native-code sandbox. The caller supplies the ItemId and is
/// responsible for distributing the grants returned by held publication.
#[derive(SystemParam)]
pub struct ItemPublisher<'w, 's> {
    world: Local<'s, WorldId>,
    data: ResMut<'w, ItemRuntimeData>,
    authority: ResMut<'w, ItemRuntimeAuthority>,
}

impl ItemPublisher<'_, '_> {
    /// Publishes an instance identity with no prototype or mandatory type payload.
    /// Registered Specialized sources can subsequently be composed through ItemWrites.
    /// This creates a data authorization target, not custody or gameplay permission.
    pub fn publish_instance(&mut self, item: ItemId) -> Result<(), ItemAccessError> {
        let owner = self.create_unpublished_owner(item)?;
        self.authority.owners.insert(item, owner);
        Ok(())
    }

    /// Publishes one untyped instance with a specialized payload and immediate custody.
    /// The returned grants address exactly that instance. A rejection publishes no
    /// instance, grants, payload or custody; issuance and ID reuse remain host policy.
    pub fn publish_held_instance<T: SpecializedData>(
        &mut self,
        inventories: &mut Inventories<'_, '_>,
        inventory: InventoryHandle,
        item: ItemId,
        schema: ItemSchema<T>,
        value: T,
    ) -> Result<(ItemReadAccess, ItemModifyAccess), ItemPublicationError> {
        inventories
            .check_world(*self.world)
            .and_then(|()| inventories.owner(inventory))
            .map_err(ItemPublicationError::Inventory)?;
        let mut owner = self.create_unpublished_owner(item)?;
        let read = owner.grant_read().map_err(ItemAccessError::Access)?;
        let modify = owner.grant_modify().map_err(ItemAccessError::Access)?;
        self.data
            .store
            .set_specialized(schema, item, value)
            .map_err(ItemAccessError::Data)?;
        if let Err(error) = inventories.insert(inventory, item) {
            self.data.store.remove_item(item);
            return Err(ItemPublicationError::Inventory(error));
        }
        self.authority.owners.insert(item, owner);
        Ok((ItemReadAccess(read), ItemModifyAccess(modify)))
    }

    fn create_unpublished_owner(
        &self,
        item: ItemId,
    ) -> Result<Owner<ItemAccessTarget, Shared>, ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        if self.authority.owners.contains_key(&item) || self.data.store.type_key(item).is_some() {
            return Err(ItemAccessError::AlreadyPublished);
        }
        self.authority
            .manager
            .create(ItemAccessTarget { item })
            .map_err(|error| ItemAccessError::Access(error.error))
    }

    /// Publishes one known definition under an externally supplied identity.
    ///
    /// Recoverable rejection leaves existing data and targets unchanged. A
    /// subsequent game operation failing does not roll back this publication.
    pub fn publish(
        &mut self,
        item: ItemId,
        definition: &ResourceName,
    ) -> Result<(), ItemAccessError> {
        if *self.world != self.data.world || *self.world != self.authority.world {
            return Err(ItemAccessError::WrongWorld);
        }
        if self.authority.owners.contains_key(&item) || self.data.store.type_key(item).is_some() {
            return Err(ItemAccessError::AlreadyPublished);
        }
        let payload = self
            .data
            .definitions
            .materialize(definition)
            .map_err(|error| ItemAccessError::UnknownDefinition(error.name))?;
        let owner = self
            .authority
            .manager
            .create(ItemAccessTarget { item })
            .map_err(|error| ItemAccessError::Access(error.error))?;
        let schema = self.data.declared_schema;
        self.data
            .store
            .set_type(schema, item, payload)
            .map_err(ItemAccessError::Data)?;
        self.authority.owners.insert(item, owner);
        Ok(())
    }
}

fn check_world(
    world: WorldId,
    data: &ItemRuntimeData,
    authority: &ItemRuntimeAuthority,
) -> Result<(), ItemAccessError> {
    if world != data.world || world != authority.world {
        return Err(ItemAccessError::WrongWorld);
    }
    Ok(())
}

fn authorized_read<R>(
    world: WorldId,
    data: &ItemRuntimeData,
    authority: &ItemRuntimeAuthority,
    item: ItemId,
    access: &ItemReadAccess,
    read: impl FnOnce(&ItemDataStore) -> Result<R, ItemAccessError>,
) -> Result<R, ItemAccessError> {
    check_world(world, data, authority)?;
    let owner = authority
        .owners
        .get(&item)
        .ok_or(ItemAccessError::UnknownItem)?;
    owner
        .protect(|scope| {
            scope.with_read(&access.0, |marker| {
                if marker.item != item {
                    return Err(ItemAccessError::Access(AccessError::ResourceMismatch));
                }
                read(&data.store)
            })
        })
        .map_err(ItemAccessError::Access)?
        .map_err(ItemAccessError::Access)?
}

/// Shared recipient access; every read still requires an exact Read grant.
///
/// Runtime resources stay private; use the authorized methods instead:
///
///
#[derive(SystemParam)]
pub struct ItemReads<'w, 's> {
    world: Local<'s, WorldId>,
    data: Res<'w, ItemRuntimeData>,
    authority: Res<'w, ItemRuntimeAuthority>,
}

impl ItemReads<'_, '_> {
    /// Reads native data only inside the current grant's protected callback.
    ///
    /// Return an owned snapshot; the callback's payload borrow cannot escape:
    ///
    ///
    pub fn with_data<R>(
        &self,
        item: ItemId,
        access: &ItemReadAccess,
        read: impl for<'data> FnOnce(&'data DeclaredItemData) -> R,
    ) -> Result<R, ItemAccessError> {
        authorized_read(
            *self.world,
            &self.data,
            &self.authority,
            item,
            access,
            |store| {
                store
                    .with_type(self.data.declared_schema, item, read)
                    .map_err(ItemAccessError::Data)?
                    .ok_or(ItemAccessError::MissingData)
            },
        )
    }

    /// Copies the native table without granting modification permission.
    ///
    /// A Modify grant does not authorize this read:
    ///
    ///
    ///
    /// An ItemId alone is not authorization:
    ///
    ///
    pub fn copy_data(
        &self,
        item: ItemId,
        access: &ItemReadAccess,
    ) -> Result<toml::Table, ItemAccessError> {
        self.with_data(item, access, |value| value.data().clone())
    }

    /// Reads a host source; an absent source returns `Ok(None)`.
    pub fn with_specialized<T: SpecializedData, R>(
        &self,
        schema: ItemSchema<T>,
        item: ItemId,
        access: &ItemReadAccess,
        read: impl for<'data> FnOnce(&'data T) -> R,
    ) -> Result<Option<R>, ItemAccessError> {
        authorized_read(
            *self.world,
            &self.data,
            &self.authority,
            item,
            access,
            |store| {
                store
                    .with_specialized(schema, item, read)
                    .map_err(ItemAccessError::Data)
            },
        )
    }
}

fn authorized_modify<R>(
    authority: &ItemRuntimeAuthority,
    item: ItemId,
    access: &ItemModifyAccess,
    operation: impl FnOnce() -> Result<R, ItemAccessError>,
) -> Result<R, ItemAccessError> {
    let owner = authority
        .owners
        .get(&item)
        .ok_or(ItemAccessError::UnknownItem)?;
    owner
        .protect(|scope| {
            scope.with_modify_permission(&access.0, |evidence| {
                if evidence.resource_id() != owner.id() {
                    return Err(ItemAccessError::Access(AccessError::ResourceMismatch));
                }
                operation()
            })
        })
        .map_err(ItemAccessError::Access)?
        .map_err(ItemAccessError::Access)?
}

/// Recipient modification capability; reading additionally requires a Read grant.
#[derive(SystemParam)]
pub struct ItemWrites<'w, 's> {
    world: Local<'s, WorldId>,
    data: ResMut<'w, ItemRuntimeData>,
    authority: Res<'w, ItemRuntimeAuthority>,
}

impl ItemWrites<'_, '_> {
    /// Reads native data with a separate Read grant.
    pub fn with_data<R>(
        &self,
        item: ItemId,
        access: &ItemReadAccess,
        read: impl for<'data> FnOnce(&'data DeclaredItemData) -> R,
    ) -> Result<R, ItemAccessError> {
        authorized_read(
            *self.world,
            &self.data,
            &self.authority,
            item,
            access,
            |store| {
                store
                    .with_type(self.data.declared_schema, item, read)
                    .map_err(ItemAccessError::Data)?
                    .ok_or(ItemAccessError::MissingData)
            },
        )
    }

    /// Copies native data with a separate Read grant.
    pub fn copy_data(
        &self,
        item: ItemId,
        access: &ItemReadAccess,
    ) -> Result<toml::Table, ItemAccessError> {
        self.with_data(item, access, |value| value.data().clone())
    }

    /// Reads one host source with a separate Read grant.
    pub fn with_specialized<T: SpecializedData, R>(
        &self,
        schema: ItemSchema<T>,
        item: ItemId,
        access: &ItemReadAccess,
        read: impl for<'data> FnOnce(&'data T) -> R,
    ) -> Result<Option<R>, ItemAccessError> {
        authorized_read(
            *self.world,
            &self.data,
            &self.authority,
            item,
            access,
            |store| {
                store
                    .with_specialized(schema, item, read)
                    .map_err(ItemAccessError::Data)
            },
        )
    }

    /// Replaces only native data, preserving definition and Specialized sources.
    ///
    /// A Read grant cannot be used as modification qualification:
    ///
    ///
    pub fn replace_data(
        &mut self,
        item: ItemId,
        access: &ItemModifyAccess,
        data: toml::Table,
    ) -> Result<(), ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        let owner = self
            .authority
            .owners
            .get(&item)
            .ok_or(ItemAccessError::UnknownItem)?;
        owner
            .protect(|scope| {
                scope.with_modify_permission(&access.0, |evidence| {
                    if evidence.resource_id() != owner.id() {
                        return Err(ItemAccessError::Access(AccessError::ResourceMismatch));
                    }
                    let schema = self.data.declared_schema;
                    let replacement = self
                        .data
                        .store
                        .with_type(schema, item, |current| current.with_replaced_data(data))
                        .map_err(ItemAccessError::Data)?
                        .ok_or(ItemAccessError::MissingData)?;
                    self.data
                        .store
                        .set_type(schema, item, replacement)
                        .map_err(ItemAccessError::Data)
                })
            })
            .map_err(ItemAccessError::Access)?
            .map_err(ItemAccessError::Access)?
    }

    /// Commits one host source after current exact-target Modify authorization.
    pub fn set_specialized<T: SpecializedData>(
        &mut self,
        schema: ItemSchema<T>,
        item: ItemId,
        access: &ItemModifyAccess,
        value: T,
    ) -> Result<(), ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        authorized_modify(&self.authority, item, access, || {
            self.data
                .store
                .set_specialized(schema, item, value)
                .map_err(ItemAccessError::Data)
        })
    }

    /// Replaces one registered source for the given unique item IDs as one commit.
    /// Checks every exact Modify grant and payload before changing any source.
    /// A returned error leaves every source unchanged; panic and payload
    /// destructor side effects are outside this guarantee.
    pub fn set_specialized_batch<T: SpecializedData>(
        &mut self,
        schema: ItemSchema<T>,
        updates: HashMap<ItemId, (&ItemModifyAccess, T)>,
    ) -> Result<(), ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        // The borrowed, private ECS authority owns every target. Revoking a
        // grant or destroying a target needs exclusive access to that resource,
        // which is excluded through the entire check and commit.
        for (&item, (access, _)) in &updates {
            authorized_modify(&self.authority, item, access, || Ok(()))?;
        }
        self.data
            .store
            .set_specialized_batch(
                schema,
                updates.into_iter().map(|(item, (_, value))| (item, value)),
            )
            .map_err(ItemAccessError::Data)
    }
}

impl ItemWrites<'_, '_> {
    /// Removes one source after exact-target Modify authorization. Other data,
    /// custody and grants are unchanged; an absent source returns false.
    pub fn remove_specialized<T: SpecializedData>(
        &mut self,
        schema: ItemSchema<T>,
        item: ItemId,
        access: &ItemModifyAccess,
    ) -> Result<bool, ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        let owner = self
            .authority
            .owners
            .get(&item)
            .ok_or(ItemAccessError::UnknownItem)?;
        owner
            .protect(|scope| {
                scope.with_modify_permission(&access.0, |evidence| {
                    if evidence.resource_id() != owner.id() {
                        return Err(ItemAccessError::Access(AccessError::ResourceMismatch));
                    }
                    self.data
                        .store
                        .remove_specialized(schema, item)
                        .map_err(ItemAccessError::Data)
                })
            })
            .map_err(ItemAccessError::Access)?
            .map_err(ItemAccessError::Access)?
    }
}

/// Trusted synchronous destruction of an exact instance's data and custody.
///
/// This reuses the existing resource-access identity and Owner, not a second
/// allocator. The caller must separately coordinate host representations and
/// caches in the same serialized operation. It grants no Player authority.
#[derive(SystemParam)]
pub struct ItemLifecycle<'w, 's> {
    world: Local<'s, WorldId>,
    data: ResMut<'w, ItemRuntimeData>,
    authority: ResMut<'w, ItemRuntimeAuthority>,
    inventories: Inventories<'w, 's>,
}

impl ItemLifecycle<'_, '_> {
    /// Ends the exact expected instance, including one owned by Public.
    ///
    /// World, publication, exact resource identity and live custody are checked
    /// before mutation. A wrong-domain/stale identity rejects even if its ItemId
    /// has been published again. Repeated destruction is an error, not success.
    /// Recoverable errors change nothing; panic/abort/OOM and payload destructor
    /// side effects are outside this guarantee.
    ///
    /// Success removes custody, drops the Owner (invalidating all grants/clones),
    /// and removes type and specialized payloads. No ID tombstone is retained;
    /// a later publication of the same business number gets a fresh resource
    /// identity. This does not reclaim a host issuer's reserved range or cursor.
    pub fn destroy(
        &mut self,
        item: ItemId,
        expected: &ItemInstanceId,
    ) -> Result<(), ItemDestructionError> {
        check_world(*self.world, &self.data, &self.authority)?;
        let owner = self
            .authority
            .owners
            .get(&item)
            .ok_or(ItemAccessError::UnknownItem)?;
        if owner.id() != expected {
            return Err(ItemAccessError::Access(AccessError::ResourceMismatch).into());
        }
        let holder = self
            .inventories
            .holder(item)?
            .ok_or(InventoryError::ItemNotHeld)?;
        // No other system can interleave these commits. Removal validates all
        // custody conditions before writing; no recoverable failure follows it.
        self.inventories.remove_destroyed_item(holder, item)?;
        drop(
            self.authority
                .owners
                .remove(&item)
                .expect("validated item Owner is still present"),
        );
        self.data.store.remove_item(item);
        Ok(())
    }
}

/// Trusted host grant issuer/revoker, not a recipient self-service capability.
#[derive(SystemParam)]
pub struct ItemAdministration<'w, 's> {
    world: Local<'s, WorldId>,
    data: Res<'w, ItemRuntimeData>,
    authority: ResMut<'w, ItemRuntimeAuthority>,
}

impl ItemAdministration<'_, '_> {
    /// Copies the existing exact resource identity without issuing a grant.
    /// Capture this when selecting an instance, not by resolving an old business
    /// number again just before destruction. This identity is not Player authority.
    pub fn instance_id(&self, item: ItemId) -> Result<ItemInstanceId, ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        self.authority
            .owners
            .get(&item)
            .map(|owner| owner.id().clone())
            .ok_or(ItemAccessError::UnknownItem)
    }

    /// Issues an independent Read grant for a published item.
    pub fn grant_read(&mut self, item: ItemId) -> Result<ItemReadAccess, ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        self.authority
            .owners
            .get_mut(&item)
            .ok_or(ItemAccessError::UnknownItem)?
            .grant_read()
            .map(ItemReadAccess)
            .map_err(ItemAccessError::Access)
    }

    /// Issues an independent Modify grant without read permission.
    pub fn grant_modify(&mut self, item: ItemId) -> Result<ItemModifyAccess, ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        self.authority
            .owners
            .get_mut(&item)
            .ok_or(ItemAccessError::UnknownItem)?
            .grant_modify()
            .map(ItemModifyAccess)
            .map_err(ItemAccessError::Access)
    }

    /// Revokes this exact item's grant and all of its token clones.
    pub fn revoke_read(
        &mut self,
        item: ItemId,
        access: &ItemReadAccess,
    ) -> Result<bool, ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        self.authority
            .owners
            .get_mut(&item)
            .ok_or(ItemAccessError::UnknownItem)?
            .revoke(&access.0.grant_id())
            .map_err(ItemAccessError::Access)
    }

    /// Revokes this exact item's Modify grant and all of its token clones.
    pub fn revoke_modify(
        &mut self,
        item: ItemId,
        access: &ItemModifyAccess,
    ) -> Result<bool, ItemAccessError> {
        check_world(*self.world, &self.data, &self.authority)?;
        self.authority
            .owners
            .get_mut(&item)
            .ok_or(ItemAccessError::UnknownItem)?
            .revoke(&access.0.grant_id())
            .map_err(ItemAccessError::Access)
    }
}
