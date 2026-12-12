//! Finite, axis-aligned integer spaces for Bevy entities, independent of gameplay.

use bevy_ecs::{
    component::Component,
    entity::{Entity, EntityHashSet},
    relationship::RelationshipTarget,
    world::{World, WorldId},
};
use std::sync::Arc;
use thiserror::Error;

/// A handle to a finite grid in one Bevy [`World`].
///
/// The dimension count and shared edge length are fixed at spawn. Each axis
/// starts at zero and excludes the edge length. Placements are sparse; the grid
/// has no backing array of cells. An atom has one position in one space at a
/// time; distinct atoms may share a point. Cloning or dropping the handle
/// does not affect the space or its atoms. Atom IDs must come from the same
/// world: Bevy's raw `Entity` values do not encode their world of origin.
/// The backing space entity and its components are managed by this module.
#[derive(Clone, Debug)]
pub struct Space {
    world: WorldId,
    entity: Entity,
    // Distinguishes this installation even if World::clear_entities restarts
    // Bevy's entity allocator and the same raw entity ID is allocated again.
    installation: SpaceBounds,
}

/// A view of the same space as a single atom of the specified dimension count.
/// Cloning or reprojecting this value does not copy or change the bound space.
#[derive(Clone, Debug)]
pub struct DimensionProjection {
    pub atom_dimensions: usize,
    pub space: Space,
}

/// An atom's spatial form, independent of which space (if any) contains it.
#[derive(Clone, Debug)]
pub enum Atom {
    Native { dimensions: usize },
    Projected(DimensionProjection),
}

impl Atom {
    pub fn dimensions(&self) -> usize {
        match self {
            Self::Native { dimensions } => *dimensions,
            Self::Projected(projection) => projection.atom_dimensions,
        }
    }

    /// Materializes a spatial atom. A projected atom requires its bound space
    /// to be live in this world and ceases to exist when that space is destroyed.
    pub fn spawn(self, world: &mut World) -> Result<Entity, SpaceError> {
        let source = match &self {
            Self::Projected(projection) => {
                projection.space.bounds(world)?;
                Some(ProjectionSource(projection.space.entity))
            }
            Self::Native { .. } => None,
        };
        let mut entity = world.spawn(AtomForm(self));
        if let Some(source) = source {
            entity.insert(source);
        }
        Ok(entity.id())
    }

    /// Reads a live atom's form, including the space a projection refers to.
    pub fn read(world: &World, atom: Entity) -> Result<&Self, SpaceError> {
        let entity = world
            .get_entity(atom)
            .map_err(|_| SpaceError::MissingAtom(atom))?;
        let form = &entity
            .get::<AtomForm>()
            .ok_or(SpaceError::NotAnAtom(atom))?
            .0;
        if let Self::Projected(projection) = form {
            projection.space.bounds(world)?;
        }
        Ok(form)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SpaceError {
    #[error("a space must have at least one axis")]
    NoAxes,
    #[error("the shared edge length must be positive, got {0}")]
    InvalidEdgeLength(i64),
    #[error("expected {expected} coordinates, got {actual}")]
    WrongDimension { expected: usize, actual: usize },
    #[error("axis {axis} coordinate {coordinate} is outside 0..{length}")]
    OutOfBounds {
        axis: usize,
        coordinate: i64,
        length: i64,
    },
    #[error("the space belongs to another ECS world")]
    WrongWorld,
    #[error("the space no longer exists")]
    MissingSpace,
    #[error("atom {0} is not a live entity in this world")]
    MissingAtom(Entity),
    #[error("entity {0} has no atom form")]
    NotAnAtom(Entity),
    #[error("atom {atom} has {actual} dimensions; the destination requires {expected}")]
    WrongAtomDimension {
        atom: Entity,
        expected: usize,
        actual: usize,
    },
    #[error("atom {0} is already placed in a space")]
    AlreadyPlaced(Entity),
    #[error("atom {0} is not placed in this space")]
    NotInSpace(Entity),
}

/// The finite grid's bounds, usable without creating any ECS entities.
#[derive(Clone, Debug)]
pub struct SpaceBounds(Arc<[i64]>);

impl SpaceBounds {
    pub fn new(dimensions: usize, edge_length: i64) -> Result<Self, SpaceError> {
        if dimensions == 0 {
            return Err(SpaceError::NoAxes);
        }
        if edge_length <= 0 {
            return Err(SpaceError::InvalidEdgeLength(edge_length));
        }
        Ok(Self(std::iter::repeat_n(edge_length, dimensions).collect()))
    }

    pub fn validate(&self, position: &[i64]) -> Result<(), SpaceError> {
        if position.len() != self.0.len() {
            return Err(SpaceError::WrongDimension {
                expected: self.0.len(),
                actual: position.len(),
            });
        }
        for (axis, (&coordinate, &length)) in position.iter().zip(self.0.iter()).enumerate() {
            if !(0..length).contains(&coordinate) {
                return Err(SpaceError::OutOfBounds {
                    axis,
                    coordinate,
                    length,
                });
            }
        }
        Ok(())
    }
}

impl AsRef<[i64]> for SpaceBounds {
    fn as_ref(&self) -> &[i64] {
        &self.0
    }
}

#[derive(Component)]
#[component(immutable, clone_behavior = Ignore)]
struct Bounds(SpaceBounds);

#[derive(Component)]
#[component(immutable, clone_behavior = Ignore)]
struct AtomForm(Atom);

#[derive(Component)]
#[component(clone_behavior = Ignore)]
#[relationship(relationship_target = ProjectedAtoms)]
struct ProjectionSource(#[relationship] Entity);

#[derive(Component)]
#[relationship_target(relationship = ProjectionSource, linked_spawn)]
struct ProjectedAtoms(EntityHashSet);

#[derive(Component)]
#[component(clone_behavior = Ignore)]
#[relationship(relationship_target = Atoms)]
struct AtomLocation {
    #[relationship]
    space: Entity,
    position: Box<[i64]>,
}

// Placement is non-owning: destroying the destination only clears locations.
#[derive(Component)]
#[relationship_target(relationship = AtomLocation)]
struct Atoms(EntityHashSet);

impl Space {
    /// Spawns a grid with at least one dimension and one positive edge length
    /// shared by every axis.
    pub fn spawn(
        world: &mut World,
        dimensions: usize,
        edge_length: i64,
    ) -> Result<Self, SpaceError> {
        let installation = SpaceBounds::new(dimensions, edge_length)?;
        let entity = world.spawn(Bounds(installation.clone())).id();
        Ok(Self {
            world: world.id(),
            entity,
            installation,
        })
    }

    /// Borrows the axis lengths of a live space in its original world.
    pub fn axis_lengths<'w>(&self, world: &'w World) -> Result<&'w [i64], SpaceError> {
        Ok(self.bounds(world)?.as_ref())
    }

    /// Exposes this space as one atom of the requested dimension count, which
    /// may be zero. Reprojecting via the same handle preserves the bound space.
    pub fn project(
        &self,
        world: &World,
        atom_dimensions: usize,
    ) -> Result<DimensionProjection, SpaceError> {
        self.bounds(world)?;
        Ok(DimensionProjection {
            atom_dimensions,
            space: self.clone(),
        })
    }

    /// Places a live atom of the same dimensionality from `world`.
    /// Rejection leaves all placements intact.
    pub fn place(
        &self,
        world: &mut World,
        atom: Entity,
        position: &[i64],
    ) -> Result<(), SpaceError> {
        let bounds = self.bounds(world)?;
        bounds.validate(position)?;
        let expected = bounds.as_ref().len();
        let actual = Atom::read(world, atom)?.dimensions();
        if actual != expected {
            return Err(SpaceError::WrongAtomDimension {
                atom,
                expected,
                actual,
            });
        }
        let mut entity = world.entity_mut(atom);
        if entity.contains::<AtomLocation>() {
            return Err(SpaceError::AlreadyPlaced(atom));
        }
        entity.insert(AtomLocation {
            space: self.entity,
            position: position.into(),
        });
        Ok(())
    }

    /// Moves a member within this space. A rejected move preserves its position.
    pub fn move_atom(
        &self,
        world: &mut World,
        atom: Entity,
        position: &[i64],
    ) -> Result<(), SpaceError> {
        self.bounds(world)?.validate(position)?;
        let mut entity = world
            .get_entity_mut(atom)
            .map_err(|_| SpaceError::MissingAtom(atom))?;
        let current = entity
            .get::<AtomLocation>()
            .filter(|location| location.space == self.entity)
            .ok_or(SpaceError::NotInSpace(atom))?;
        if &*current.position != position {
            entity.insert(AtomLocation {
                space: self.entity,
                position: position.into(),
            });
        }
        Ok(())
    }

    /// Removes a member's location without despawning it. Despawning an atom
    /// directly also removes it from the space.
    pub fn remove(&self, world: &mut World, atom: Entity) -> Result<(), SpaceError> {
        self.bounds(world)?;
        let mut entity = world
            .get_entity_mut(atom)
            .map_err(|_| SpaceError::MissingAtom(atom))?;
        if entity
            .get::<AtomLocation>()
            .is_none_or(|location| location.space != self.entity)
        {
            return Err(SpaceError::NotInSpace(atom));
        }
        entity.remove::<AtomLocation>();
        Ok(())
    }

    /// Returns the position of a member, or `None` for a live nonmember.
    pub fn position<'w>(
        &self,
        world: &'w World,
        atom: Entity,
    ) -> Result<Option<&'w [i64]>, SpaceError> {
        self.bounds(world)?;
        let entity = world
            .get_entity(atom)
            .map_err(|_| SpaceError::MissingAtom(atom))?;
        Ok(entity
            .get::<AtomLocation>()
            .filter(|location| location.space == self.entity)
            .map(|location| location.position.as_ref()))
    }

    /// Iterates placed atoms and their coordinates in unspecified order.
    pub fn atoms<'w>(
        &self,
        world: &'w World,
    ) -> Result<impl Iterator<Item = (Entity, &'w [i64])> + 'w, SpaceError> {
        self.bounds(world)?;
        Ok(world
            .get::<Atoms>(self.entity)
            .into_iter()
            .flat_map(RelationshipTarget::iter)
            .map(|atom| {
                let location = world
                    .get::<AtomLocation>(atom)
                    .expect("the ECS relationship must reference a placed atom");
                (atom, location.position.as_ref())
            }))
    }

    /// Finds all atoms at a valid point by scanning placed atoms, not grid cells.
    pub fn atoms_at<'w>(
        &self,
        world: &'w World,
        position: &'w [i64],
    ) -> Result<impl Iterator<Item = Entity> + 'w, SpaceError> {
        self.bounds(world)?.validate(position)?;
        Ok(self
            .atoms(world)?
            .filter_map(move |(atom, current)| (current == position).then_some(atom)))
    }

    /// Destroys the space, invalidates its handles and despawns spatial atoms
    /// projected from it. Other atoms positioned here only lose their location.
    pub fn destroy(self, world: &mut World) -> Result<(), SpaceError> {
        self.bounds(world)?;
        world
            .try_despawn(self.entity)
            .map_err(|_| SpaceError::MissingSpace)
    }

    fn bounds<'w>(&self, world: &'w World) -> Result<&'w SpaceBounds, SpaceError> {
        if world.id() != self.world {
            return Err(SpaceError::WrongWorld);
        }
        world
            .get::<Bounds>(self.entity)
            .map(|bounds| &bounds.0)
            .filter(|bounds| Arc::ptr_eq(&bounds.0, &self.installation.0))
            .ok_or(SpaceError::MissingSpace)
    }
}
