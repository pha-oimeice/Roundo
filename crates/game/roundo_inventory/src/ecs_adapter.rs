//! Immediate owner validation and exact post-invalidation cleanup.

use crate::{
    InventoryError, InventoryHandle, InventoryOwner, ItemId, id::Custodian, store::InventoryStore,
};
use bevy::{
    ecs::{entity_disabling::Disabled, query::Allow, system::SystemParam, world::WorldId},
    prelude::*,
};
use roundo_contracts::PlayerId;
use roundo_player::{Player, PlayerRegistry};

type Result<T> = std::result::Result<T, InventoryError>;

/// Installs the inventory store with one World-lifetime Public inventory.
/// Player discard spills direct items to Public; live Players keep their custody.
#[derive(Default)]
pub struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        assert!(
            !app.world().contains_resource::<InventoryStore>(),
            "InventoryPlugin refuses to replace an existing inventory store"
        );
        let mut store = InventoryStore::try_new(app.world().id())
            .expect("InventoryPlugin identity allocation failed; no inventory published");
        store
            .install_public()
            .expect("Public inventory allocation failed");
        app.insert_resource(store)
            .init_resource::<PlayerRegistry>()
            .add_observer(clear_discarded_player);
    }
}

fn clear_discarded_player(
    event: On<Discard<Player>>,
    players: Query<&Player, Allow<Disabled>>,
    mut commands: Commands,
) {
    let entity = event.entity;
    let Ok(player) = players.get(entity) else {
        return;
    };
    let id = player.id();
    // The Player discard hook unregisters the exact instance after this observer.
    commands.queue(move |world: &mut World| {
        if world.resource::<PlayerRegistry>().player_entity(id) == Some(entity) {
            return;
        }
        let world_id = world.id();
        if let Some(mut store) = world.get_resource_mut::<InventoryStore>()
            && store.check_world(world_id).is_ok()
        {
            store.clear_player(id, entity);
        }
    });
}

/// Trusted local, immediate inventory access; not Player or disclosure authority.
///
/// Requires the installed resource even for reads and exclusively borrows it, so
/// structural commits are serial. Every call first rechecks the current World,
/// then domain/identity, then exact owner liveness before any custody checks/write.
/// Handles/owners are valid only in this World and store epoch while the exact owner
/// remains live. Removal invalidates a handle; store rebuild invalidates all old
/// handles/owners; owner invalidation rejects normal access immediately, even if
/// cleanup is delayed.
///
/// IDs are caller-supplied identities unique among live items, not issued here.
/// A reused number alone cannot distinguish instances; callers must separately
/// validate exact item identity before acting on a retained request.
/// All returned `Err`s leave inventory structure unchanged. Checks and synchronous
/// commits run without external rules, callbacks, async work or clock advancement;
/// this is not a transaction for external data, side effects, panic/abort or OOM.
/// Snapshots are owned, unordered, do not track updates and grant no disclosure right.
#[derive(SystemParam)]
pub struct Inventories<'w, 's> {
    world: Local<'s, WorldId>,
    registry: Res<'w, PlayerRegistry>,
    players: Query<'w, 's, &'static Player, Allow<Disabled>>,
    store: ResMut<'w, InventoryStore>,
}

impl Inventories<'_, '_> {
    fn live(&self, custodian: Custodian) -> Result<()> {
        let live = match custodian {
            Custodian::Public => return self.store.public().map(|_| ()),
            Custodian::Player { id, entity } => {
                self.registry.player_entity(id) == Some(entity)
                    && self
                        .players
                        .get(entity)
                        .is_ok_and(|player| player.id() == id)
            }
        };
        live.then_some(()).ok_or(InventoryError::OwnerNotLive)
    }

    fn check_owner(&self, owner: InventoryOwner) -> Result<()> {
        if owner.domain != self.store.domain() {
            return Err(InventoryError::WrongDomain);
        }
        self.live(owner.custodian)
    }

    fn check_inventory(&self, handle: InventoryHandle) -> Result<()> {
        self.live(self.store.owner(handle)?.custodian)
    }

    /// Rejects composition with a capability from another World.
    pub fn check_world(&self, world: WorldId) -> Result<()> {
        if *self.world != world {
            return Err(InventoryError::WrongDomain);
        }
        self.store.check_world(world)
    }

    /// The unique unrestricted fallback inventory of this World/store.
    /// Public custody does not imply a physical representation or data grant.
    pub fn public_inventory(&self) -> Result<InventoryHandle> {
        self.store.check_world(*self.world)?;
        let handle = self.store.public()?;
        self.check_inventory(handle)?;
        Ok(handle)
    }

    /// Public is owned by this store for its entire lifetime.
    /// The opaque owner may be queried, but cannot create extra Public inventories.
    pub fn public_owner(&self) -> Result<InventoryOwner> {
        self.store.owner(self.public_inventory()?)
    }

    /// Returns this inventory's owner after World, identity and exact liveness checks.
    /// The returned identity grants no Player access and can become stale later.
    pub fn owner(&self, handle: InventoryHandle) -> Result<InventoryOwner> {
        self.store.check_world(*self.world)?;
        self.check_inventory(handle)?;
        self.store.owner(handle)
    }

    /// Owned unordered snapshot of all inventories, including Public.
    /// Checks World and each exact owner's liveness; any invalid entry fails the
    /// entire read without repairing or silently omitting it. O(allocated slots).
    /// This trusted-local enumeration is not permission to disclose the result.
    pub fn all(&self) -> Result<Vec<InventoryHandle>> {
        self.store.check_world(*self.world)?;
        let handles = self.store.all();
        for handle in &handles {
            self.check_inventory(*handle)?;
        }
        Ok(handles)
    }

    /// Selects a live Player directly, not a Controller controlled by them.
    /// The returned selection is local to the store; it grants no authorization.
    pub fn bind_player(&self, id: PlayerId) -> Result<InventoryOwner> {
        self.store.check_world(*self.world)?;
        let entity = self
            .registry
            .player_entity(id)
            .ok_or(InventoryError::OwnerNotLive)?;
        self.bind(Custodian::Player { id, entity })
    }

    fn bind(&self, custodian: Custodian) -> Result<InventoryOwner> {
        self.live(custodian)?;
        Ok(InventoryOwner {
            domain: self.store.domain(),
            custodian,
        })
    }

    /// Immediately registers an empty inventory for a local live owner.
    /// Checks World, owner domain (`WrongDomain`), then liveness (`OwnerNotLive`),
    /// then allocates identity (`IdentityExhausted` with no partial registration).
    /// Multiple independent inventories per owner are allowed; no Entity is spawned.
    pub fn create(&mut self, owner: InventoryOwner) -> Result<InventoryHandle> {
        self.store.check_world(*self.world)?;
        self.check_owner(owner)?;
        self.store.create(owner)
    }

    /// Retires an ordinary inventory and transfers its direct items to Public.
    /// Checks World, identity, then owner liveness; Public removal is rejected.
    /// Does not alter the items, their own inventories, IDs/data, or spawn physics.
    /// Cost is proportional to direct members; `Err` changes nothing.
    pub fn remove(&mut self, handle: InventoryHandle) -> Result<()> {
        self.store.check_world(*self.world)?;
        self.check_inventory(handle)?;
        self.store.remove(handle)
    }

    /// Immediately records an externally supplied ID, without reading item data.
    /// World -> H domain/structure -> live owner -> unheld ID; duplicate custody,
    /// including in this same inventory, is `ItemAlreadyHeld`. Identity/liveness
    /// errors take priority; `Err` changes nothing. Expected O(1), no Entity spawn.
    pub fn insert(&mut self, handle: InventoryHandle, item: ItemId) -> Result<()> {
        self.store.check_world(*self.world)?;
        self.check_inventory(handle)?;
        self.store.insert(handle, item)
    }

    /// Immediately throws a direct item into Public without changing its data.
    /// Taking from Public itself validates custody then succeeds unchanged.
    /// World -> H identity -> live owner -> source custody. `Err` changes nothing;
    /// expected O(1). No physical representation or nested traversal is created.
    pub fn take(&mut self, handle: InventoryHandle, item: ItemId) -> Result<()> {
        self.store.check_world(*self.world)?;
        self.check_inventory(handle)?;
        self.store.take(handle, item)
    }

    /// Removes the final custody entry during trusted item destruction, including
    /// from Public. Unlike `take`, this never transfers the item to another owner.
    ///
    /// This is only the inventory part of a terminal lifecycle commit: the caller
    /// must validate the exact item instance and end its lifetime in the same
    /// serialized operation. Never use this to detach a still-live item. Checks
    /// World, inventory identity, live owner and source membership before writing;
    /// any `Err` leaves custody unchanged. Does not reserve or blacklist the ID.
    pub fn remove_destroyed_item(&mut self, handle: InventoryHandle, item: ItemId) -> Result<()> {
        self.store.check_world(*self.world)?;
        self.check_inventory(handle)?;
        self.store.remove_destroyed_item(handle, item)
    }

    /// Atomically and immediately moves custody and both member sets, expected O(1).
    /// Order: World -> source structure -> target structure -> source live ->
    /// target live -> source custody. Thus both structural identities precede liveness
    /// checks; `WrongDomain` precedes `InvalidInventory` within each identity.
    /// Same-inventory transfers still perform every check, then succeed unchanged.
    /// `ItemNotHeld` includes unregistered and other-holder IDs. Any `Err` leaves
    /// structure unchanged; no capacity/type/rules or external effects are transacted.
    pub fn transfer(
        &mut self,
        source: InventoryHandle,
        target: InventoryHandle,
        item: ItemId,
    ) -> Result<()> {
        self.store.check_world(*self.world)?;
        let source_owner = self.store.owner(source)?;
        let target_owner = self.store.owner(target)?;
        self.live(source_owner.custodian)?;
        self.live(target_owner.custodian)?;
        self.store.transfer(source, target, item)
    }

    /// Owned unordered ID snapshot, O(output); not a live view or disclosure grant.
    /// World -> H domain/structure -> live owner; errors are not silently cleaned.
    /// Does not change custody; later mutations do not change this Vec.
    pub fn items(&self, handle: InventoryHandle) -> Result<Vec<ItemId>> {
        self.store.check_world(*self.world)?;
        self.check_inventory(handle)?;
        self.store.items(handle)
    }

    /// Current direct member count, O(1), after World, identity and liveness checks.
    /// The count is not a capacity restriction.
    pub fn item_count(&self, handle: InventoryHandle) -> Result<usize> {
        self.store.check_world(*self.world)?;
        self.check_inventory(handle)?;
        self.store.item_count(handle)
    }

    /// Expected O(1) indexed lookup after the World check. No registration gives
    /// `Ok(None)` without inserting anything. A registered H is structurally
    /// validated, then its owner: delayed dead-owner custody is
    /// `Err(OwnerNotLive)`, never disguised as None or silently cleaned.
    pub fn holder(&self, item: ItemId) -> Result<Option<InventoryHandle>> {
        self.store.check_world(*self.world)?;
        let holder = self.store.holder(item)?;
        if let Some(handle) = holder {
            self.check_inventory(handle)?;
        }
        Ok(holder)
    }

    /// Owned unordered inventory snapshot for this exact owner, O(output).
    /// World -> owner domain -> exact liveness. An owner without inventories returns
    /// an empty Vec. No scan of other owners, live tracking, or disclosure rights.
    pub fn for_owner(&self, owner: InventoryOwner) -> Result<Vec<InventoryHandle>> {
        self.store.check_world(*self.world)?;
        self.check_owner(owner)?;
        self.store.for_owner(owner)
    }

    /// O(1) read-only structural registration count after checking World.
    /// Does not inspect/clean owners: delayed invalid registrations still count.
    /// This is not evidence that all player inventories are live.
    pub fn len(&self) -> Result<usize> {
        self.store.check_world(*self.world)?;
        Ok(self.store.len())
    }
}
