use bevy::{
    ecs::{entity_disabling::Disabled, query::Allow, system::SystemParam},
    prelude::*,
};
use roundo_contracts::PlayerId;
use roundo_creature::{BodyInstanceIds, TestLifePrototype};
use roundo_life::{
    ConceptBodyFactory, ConceptBodyHandle, ConceptBodyPrototype, FactoryError, LifeInstances,
    with_life_administration,
};
use roundo_player::{Player, PlayerRegistry};

/// Temporary session ownership, attached to the joining Player entity.
/// It grants neither Controller access nor Life Event/State permissions.
#[derive(Clone, Copy, Component)]
pub(super) struct DebugJoinBodies {
    intent: ConceptBodyHandle,
    pub(super) execution: ConceptBodyHandle,
    record: ConceptBodyHandle,
}

/// Read-only projection of the live Concept Bodies owned by a local player.
#[derive(SystemParam)]
pub(in crate::launcher) struct OwnedConceptBodies<'w, 's> {
    registry: Res<'w, PlayerRegistry>,
    owners: Query<'w, 's, (&'static Player, &'static DebugJoinBodies)>,
    instances: LifeInstances<'w, 's>,
}

impl OwnedConceptBodies<'_, '_> {
    pub(in crate::launcher) fn for_player(
        &self,
        id: PlayerId,
    ) -> impl Iterator<Item = Entity> + '_ {
        self.registry
            .player_entity(id)
            .and_then(|owner| self.owners.get(owner).ok())
            .filter(|(player, _)| player.id() == id)
            .into_iter()
            .flat_map(|(_, bodies)| [bodies.intent, bodies.execution, bodies.record])
            .filter_map(|body| self.instances.resolve_body(body).ok())
    }
}

pub(super) fn create_debug_join_bodies(world: &mut World, owner: Entity) {
    let (intent_id, execution_id, record_id) = {
        let mut ids = world.resource_mut::<BodyInstanceIds>();
        (ids.intent(), ids.execution(), ids.record())
    };
    let recipe = TestLifePrototype::default();
    let bodies = with_life_administration(world, |world, admin| DebugJoinBodies {
        intent: ConceptBodyFactory::create(
            world,
            admin,
            ConceptBodyPrototype::new(recipe.intent.materialize(intent_id)),
        )
        .expect("create debug intent body"),
        // Physical attributes are attached once terrain is ready.
        execution: ConceptBodyFactory::create(
            world,
            admin,
            ConceptBodyPrototype::new(execution_id),
        )
        .expect("create debug execution body"),
        record: ConceptBodyFactory::create(
            world,
            admin,
            ConceptBodyPrototype::new(recipe.record.materialize(record_id)),
        )
        .expect("create debug record body"),
    });
    world.entity_mut(owner).insert(bodies);
}

pub(super) fn retire_debug_bodies_with_player(
    discard: On<Discard<Player>>,
    owned: Query<&DebugJoinBodies, Allow<Disabled>>,
    mut commands: Commands,
) {
    let owner = discard.entity;
    let Ok(&bodies) = owned.get(owner) else {
        return;
    };
    commands.entity(owner).try_remove::<DebugJoinBodies>();
    commands.queue(move |world: &mut World| {
        with_life_administration(world, |world, admin| {
            for body in [bodies.record, bodies.execution, bodies.intent] {
                match ConceptBodyFactory::remove(world, admin, body) {
                    Ok(()) | Err(FactoryError::InstanceNotFound) => {}
                    Err(error) => panic!("Could not retire debug body {body:?}: {error:?}"),
                }
            }
        });
    });
}
