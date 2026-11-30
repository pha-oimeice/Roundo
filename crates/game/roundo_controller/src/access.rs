use bevy::{
    ecs::system::SystemParam,
    prelude::{Entity, Query, Res, With},
};
use roundo_contracts::{ControllerAccessLevel, PlayerId};
use roundo_creature::IntentBodyId;
use roundo_life::LifeInstances;
use roundo_player::{Player, PlayerRegistry};
use std::collections::HashSet;

use super::{Controller, ControllerRegistry};

/// Read-only projection of a live Player's ReadWrite Controller grants.
#[derive(SystemParam)]
pub struct ControllableIntentBodies<'w, 's> {
    player_registry: Res<'w, PlayerRegistry>,
    controller_registry: Res<'w, ControllerRegistry>,
    players: Query<'w, 's, &'static Player>,
    controllers: Query<'w, 's, &'static Controller>,
    intents: Query<'w, 's, (), With<IntentBodyId>>,
    instances: LifeInstances<'w, 's>,
}

impl ControllableIntentBodies<'_, '_> {
    /// Returns each live target once, even when several granted domains lead to it.
    /// A grant is not an acquisition: this neither checks occupation nor enables submission.
    pub fn for_player(&self, id: PlayerId) -> impl Iterator<Item = Entity> + '_ {
        let player = self
            .player_registry
            .player_entity(id)
            .and_then(|entity| self.players.get(entity).ok())
            .filter(|player| player.id() == id);
        let mut seen = HashSet::new();
        player
            .into_iter()
            .flat_map(move |player| {
                player.controller_accesses().filter_map(move |(id, level)| {
                    if level != ControllerAccessLevel::ReadWrite
                        || player.controller_access_revision(id).is_none()
                    {
                        return None;
                    }
                    let entity = self.controller_registry.controller_entity(id)?;
                    let controller = self.controllers.get(entity).ok()?;
                    if controller.id != id {
                        return None;
                    }
                    controller
                        .target
                        .resolve(|handle| self.instances.resolve_body(handle).ok())
                        .filter(|&target| self.intents.contains(target))
                })
            })
            .filter(move |&target| seen.insert(target))
    }
}
