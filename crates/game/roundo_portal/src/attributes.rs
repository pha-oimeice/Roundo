//! Native portal capability and endpoint attributes, separate from teleport work.
//!
//! These values opt an object into a behavior; attaching them does not acquire
//! player control, load content or change World/session ownership.

use avian3d::prelude::{CollisionEventsEnabled, Sensor};
use bevy::prelude::{Component, Entity, Transform};

/// Explicitly opts an object into a portal teleportation mode.
///
/// Attach this to the object's root entity, not a child collider. An object
/// without this component cannot traverse a portal.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(Transform)]
pub enum TeleportObject {
    /// Changes only the object's position in one physics step.
    Discrete,
    /// Selects continuous traversal, which is not implemented. Does not teleport.
    Continuous,
}

/// A block-attached portal entrance linked to another portal entity.
///
/// The entity must also have a collider describing the entrance volume. The
/// required sensor and collision-event components make that collider a trigger
/// rather than a physical obstacle. Parent the entity to its host block (or to
/// the entity owning that block) to attach the logic spatially.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(Transform, Sensor, CollisionEventsEnabled)]
pub struct Portal {
    destination: Entity,
}

impl Portal {
    pub const fn new(destination: Entity) -> Self {
        Self { destination }
    }

    pub const fn destination(self) -> Entity {
        self.destination
    }

    pub fn set_destination(&mut self, destination: Entity) {
        self.destination = destination;
    }
}
