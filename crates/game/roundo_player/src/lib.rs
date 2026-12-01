//! World-local Player identities and Controller Access.

use bevy::{
    ecs::{lifecycle::HookContext, world::DeferredWorld},
    prelude::{Component, Entity, Resource, World},
};
use roundo_contracts::{ControllerAccessLevel, ControllerId, PlayerId};
use roundo_toolbox::id_generator::IdGenerator;
use std::collections::HashMap;

/// One live, world-local player instance. Save identities are not registered here.
#[derive(Component, Debug, Eq, PartialEq)]
#[component(on_discard = unregister_player)]
pub struct Player {
    id: PlayerId,
    pub name: String,
    controller_access: HashMap<ControllerId, ControllerAccessLevel>,
    access_revision: HashMap<ControllerId, Option<u64>>,
}

impl Player {
    pub fn id(&self) -> PlayerId {
        self.id
    }

    /// Returns the authorization level for a Controller, defaulting to None.
    pub fn controller_access(&self, controller_id: ControllerId) -> ControllerAccessLevel {
        self.controller_access
            .get(&controller_id)
            .copied()
            .unwrap_or_default()
    }

    /// Monotonic revocation stamp; None permanently denies access on exhaustion.
    pub fn controller_access_revision(&self, controller_id: ControllerId) -> Option<u64> {
        self.access_revision
            .get(&controller_id)
            .copied()
            .unwrap_or(Some(0))
    }

    /// Sets this Player's Controller Access. `None` removes the stored entry.
    pub fn set_controller_access(
        &mut self,
        controller_id: ControllerId,
        level: ControllerAccessLevel,
    ) {
        if self.controller_access(controller_id) == ControllerAccessLevel::ReadWrite
            && level != ControllerAccessLevel::ReadWrite
        {
            let next = self
                .controller_access_revision(controller_id)
                .and_then(|n| n.checked_add(1));
            self.access_revision.insert(controller_id, next);
        }
        match level {
            ControllerAccessLevel::None => {
                self.controller_access.remove(&controller_id);
            }
            _ => {
                self.controller_access.insert(controller_id, level);
            }
        }
    }

    /// Iterates the explicitly granted Controller Access entries in no order.
    pub fn controller_accesses(
        &self,
    ) -> impl Iterator<Item = (ControllerId, ControllerAccessLevel)> + '_ {
        self.controller_access
            .iter()
            .map(|(&id, &level)| (id, level))
    }
}

#[derive(Resource, Debug)]
pub struct PlayerRegistry {
    ids: IdGenerator<u64>,
    entities_by_id: HashMap<PlayerId, Entity>,
}

impl Default for PlayerRegistry {
    fn default() -> Self {
        Self {
            ids: IdGenerator::new(1),
            entities_by_id: HashMap::new(),
        }
    }
}

impl PlayerRegistry {
    /// Returns the authoritative ECS entity for one live Player instance.
    pub fn player_entity(&self, player_id: PlayerId) -> Option<Entity> {
        self.entities_by_id.get(&player_id).copied()
    }
}

fn unregister_player(mut world: DeferredWorld, context: HookContext) {
    let Some(player) = world.get::<Player>(context.entity) else {
        return;
    };
    let id = player.id;
    if let Some(mut registry) = world.get_resource_mut::<PlayerRegistry>()
        && registry.player_entity(id) == Some(context.entity)
    {
        registry.entities_by_id.remove(&id);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpawnPlayerError {
    IdExhausted,
}

/// Creates a fresh instance; retired IDs are never issued again in this World.
/// If allocation fails, no Player entity is created.
pub fn spawn_player(world: &mut World, name: String) -> Result<PlayerId, SpawnPlayerError> {
    world.init_resource::<PlayerRegistry>();
    let id = PlayerId(
        world
            .resource_mut::<PlayerRegistry>()
            .ids
            .get_next()
            .ok_or(SpawnPlayerError::IdExhausted)?,
    );
    let entity = world
        .spawn(Player {
            id,
            name,
            controller_access: HashMap::new(),
            access_revision: HashMap::new(),
        })
        .id();
    world
        .resource_mut::<PlayerRegistry>()
        .entities_by_id
        .insert(id, entity);
    Ok(id)
}
