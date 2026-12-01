//! World-local Player poses and administrative queries.
use super::{PlayerId, SceneId};
use bevy::{
    ecs::system::SystemParam,
    prelude::{Component, Entity, Query, Res, Transform, Vec3, With},
};
use roundo_player::{Player, PlayerRegistry};

#[derive(Component, Clone, Copy, Debug, Default)]
/// Marks entities owned by the authoritative presence server.
pub struct ServerPlayer;

/// Process-owned administrative projection of one authoritative Player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ServerPlayerSnapshot {
    pub player_id: PlayerId,
    pub scene_id: SceneId,
    pub translation: [f32; 3],
}

/// Domain-owned administrative interface used by server command adapters.
///
/// Presence retains lookup, ordering and pose validation.
#[derive(SystemParam)]
pub struct PresenceAdmin<'w, 's> {
    registry: Option<Res<'w, PlayerRegistry>>,
    players: Query<
        'w,
        's,
        (
            Entity,
            &'static Player,
            &'static PlayerScene,
            &'static mut Transform,
        ),
        With<ServerPlayer>,
    >,
}

impl PresenceAdmin<'_, '_> {
    pub fn players(&self) -> Vec<ServerPlayerSnapshot> {
        let Some(registry) = &self.registry else {
            return Vec::new();
        };
        let mut players = self
            .players
            .iter()
            .filter(|(entity, player, _, _)| registry.player_entity(player.id()) == Some(*entity))
            .map(|(_, player, scene, transform)| snapshot(player.id(), scene, transform))
            .collect::<Vec<_>>();
        players.sort_unstable_by_key(|player| player.player_id);
        players
    }

    pub fn player(&self, player_id: PlayerId) -> Option<ServerPlayerSnapshot> {
        let entity = self.registry.as_ref()?.player_entity(player_id)?;
        let (_, player, scene, transform) = self.players.get(entity).ok()?;
        (player.id() == player_id).then(|| snapshot(player_id, scene, transform))
    }

    /// Replaces an authoritative Player position after rejecting non-finite input.
    pub fn teleport(&mut self, player_id: PlayerId, translation: [f32; 3]) -> Option<[f32; 3]> {
        if !translation.into_iter().all(f32::is_finite) {
            return None;
        }
        let entity = self.registry.as_ref()?.player_entity(player_id)?;
        let (_, player, _, mut transform) = self.players.get_mut(entity).ok()?;
        if player.id() != player_id {
            return None;
        }
        transform.translation = Vec3::from_array(translation);
        Some(transform.translation.to_array())
    }
}

fn snapshot(
    player_id: PlayerId,
    scene: &PlayerScene,
    transform: &Transform,
) -> ServerPlayerSnapshot {
    ServerPlayerSnapshot {
        player_id,
        scene_id: scene.scene_id,
        translation: transform.translation.to_array(),
    }
}

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlayerScene {
    pub scene_id: SceneId,
}
