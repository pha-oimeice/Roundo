//! Native Controller registration and targeted retirement.

use super::*;
use bevy::{
    ecs::system::{SystemParam, SystemState},
    prelude::{Commands, With},
};

#[derive(SystemParam)]
pub(super) struct ControllerRetirement<'w, 's> {
    commands: Commands<'w, 's>,
    registry: ResMut<'w, ControllerRegistry>,
    players: Query<'w, 's, &'static mut Player>,
}
impl ControllerRetirement<'_, '_> {
    fn clear_access(&mut self, id: ControllerId) {
        for mut player in &mut self.players {
            player.set_controller_access(id, ControllerAccessLevel::None);
        }
    }
    fn clear_access_and_despawn(&mut self, id: ControllerId, entity: Entity) {
        // Revoke before deferred removal hooks, including when they panic.
        self.clear_access(id);
        self.commands.entity(entity).try_despawn();
    }
    pub(super) fn retire_selected(&mut self, id: ControllerId, entity: Entity) {
        if self.registry.unregister_id(id).is_none() {
            return;
        }
        self.clear_access_and_despawn(id, entity);
    }
    fn cleanup_exact(&mut self, id: ControllerId, entity: Entity) {
        if self.registry.controller_entity(id) == Some(entity) {
            self.registry.unregister_id(id);
        }
        self.clear_access_and_despawn(id, entity);
    }
    pub(super) fn reconcile_removed(&mut self, entity: Entity) {
        let Some(id) = self.registry.unregister_entity(entity) else {
            return;
        };
        self.clear_access(id);
    }
}

#[derive(SystemParam)]
struct ControllerStructure<'w, 's> {
    retirement: ControllerRetirement<'w, 's>,
    intents: Query<'w, 's, (), With<IntentBodyId>>,
    controllers: Query<'w, 's, &'static Controller>,
}
impl ControllerStructure<'_, '_> {
    fn register(
        &mut self,
        target: Entity,
        domain: IntentDomain,
    ) -> Result<(ControllerId, Entity), RegisterControllerError> {
        if !self.intents.contains(target) {
            return Err(RegisterControllerError::IntentBodyNotFound);
        }
        for &entity in self.retirement.registry.entities_by_id.values() {
            let Ok(existing) = self.controllers.get(entity) else {
                continue;
            };
            if existing.target == target && existing.domain.overlaps(domain) {
                return Err(RegisterControllerError::OverlappingIntentDomain {
                    existing_controller: existing.id,
                });
            }
        }
        let id = ControllerId(self.retirement.registry.next_controller_id);
        self.retirement.registry.next_controller_id = self
            .retirement
            .registry
            .next_controller_id
            .checked_add(1)
            .ok_or(RegisterControllerError::IdExhausted)?;
        // Retain the reserved entity before deferred hooks run so that cleanup
        // can address the exact Controller even if an on-add hook panics.
        let entity = self
            .retirement
            .commands
            .spawn(Controller {
                id,
                target,
                domain,
                current_owner: None,
            })
            .id();
        self.retirement.registry.entities_by_id.insert(id, entity);
        Ok((id, entity))
    }
    fn registration_live(
        &self,
        id: ControllerId,
        entity: Entity,
        target: Entity,
        domain: IntentDomain,
    ) -> bool {
        self.retirement.registry.controller_entity(id) == Some(entity)
            && self.controllers.get(entity).is_ok_and(|controller| {
                controller.id == id && controller.target == target && controller.domain == domain
            })
            && self.intents.contains(target)
    }
    fn remove(&mut self, id: ControllerId) -> Result<(), ControllerControlError> {
        let entity = self
            .retirement
            .registry
            .controller_entity(id)
            .filter(|&entity| {
                self.controllers
                    .get(entity)
                    .is_ok_and(|controller| controller.id == id)
            })
            .ok_or(ControllerControlError::ControllerNotFound)?;
        self.retirement.cleanup_exact(id, entity);
        Ok(())
    }
}

pub(super) fn register_target(
    world: &mut World,
    target: Entity,
    domain: IntentDomain,
) -> Result<ControllerId, RegisterControllerError> {
    world.init_resource::<ControllerRegistry>();
    let mut state = SystemState::<ControllerStructure>::new(world);
    let (id, entity) = state
        .get_mut(world)
        .expect("Controller registry initialized")
        .register(target, domain)?;
    let applied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| state.apply(world)));
    let live = applied.is_ok()
        && state
            .get_mut(world)
            .expect("Controller registry initialized")
            .registration_live(id, entity, target, domain);
    if !live {
        // Use a new command buffer after a deferred hook panic.
        let mut cleanup = SystemState::<ControllerRetirement>::new(world);
        cleanup
            .get_mut(world)
            .expect("Controller registry initialized")
            .cleanup_exact(id, entity);
        cleanup.apply(world);
    }
    if let Err(payload) = applied {
        std::panic::resume_unwind(payload);
    }
    if live {
        Ok(id)
    } else {
        Err(RegisterControllerError::IntentBodyNotFound)
    }
}

pub(super) fn remove(world: &mut World, id: ControllerId) -> Result<(), ControllerControlError> {
    world.init_resource::<ControllerRegistry>();
    let mut state = SystemState::<ControllerStructure>::new(world);
    state
        .get_mut(world)
        .expect("Controller registry initialized")
        .remove(id)?;
    state.apply(world);
    Ok(())
}
