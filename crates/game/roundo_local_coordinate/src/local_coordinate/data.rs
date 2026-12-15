use crate::local_coordinate::attributes::LocalCoordinateTransform;
use bevy::prelude::{Component, Entity, IVec3, Message, Vec3};
use roundo_contracts::LocalCoordinateId;
use roundo_infrastructure::{
    dsa::data_structure::tree::{BreadthFirstLosslessSvo, FixedDepthOctree},
    mod_manager::ResourceName,
    toolbox::CRUDRequest,
};
use roundo_proc_macro::identifier;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Chunk edges are powers of two so local positions map directly to octree paths.
pub const CHUNK_EDGE_LENGTH: i32 = crate::CHUNK_EDGE_LENGTH as i32;
identifier!(
    #[derive(serde::Deserialize, serde::Serialize)]
    AtomicVoxelId,
    u32
);
pub type AtomicVoxel = AtomicVoxelId;

pub const EMPTY_VOXEL_ID: AtomicVoxelId = AtomicVoxelId(0);
pub const SOLID_VOXEL_ID: AtomicVoxelId = AtomicVoxelId(1);

/// Loaded Mod Resource definition bound to one stable compact voxel ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalAtomicVoxelData {
    pub name: ResourceName,
    pub placeable: bool,
    /// Nonempty list of model IDs in declaration order, not asset paths.
    pub models: Vec<String>,
    /// None disables procedural generation for this voxel.
    pub procedure_generator: Option<String>,
    /// None inherits the active model's or generator's packaged collider.
    pub collider_model: Option<String>,
}

/// Chunk-owned persistent data associated with one atomic voxel identifier.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LocalAtomicVoxelData {
    pub(crate) occurrences: usize,
}

/// A voxel change expressed in local-coordinate space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PositionedAtomicVoxel {
    pub position: IVec3,
    pub voxel: AtomicVoxel,
}

/// Shared CRUD input for authoritative local-coordinate voxel state.
#[derive(Message, Debug, Clone)]
pub struct LocalCoordinateCRUDMessage(pub LocalCoordinateCRUDMessageEnum);

pub type LocalCoordinateCRUDMessageEnum = CRUDRequest<Entity, Vec<PositionedAtomicVoxel>>;

/// A sparse fixed-size voxel region backed by an editable octree.
pub struct Chunk {
    pub(super) octree: FixedDepthOctree<AtomicVoxel>,
    pub(crate) read_only_svo: Option<Arc<BreadthFirstLosslessSvo<AtomicVoxel>>>,
    pub local_atomic_voxel_data: HashMap<AtomicVoxelId, LocalAtomicVoxelData>,
    pub solid_count: usize,
    pub(super) occupancy: super::chunk::ChunkOccupancy,
    /// Coordinate revision at installation; distinguishes unload/reload of one position.
    pub(crate) installation_revision: u64,
    /// Monotonic revision of this chunk's authoritative voxel contents.
    pub(crate) content_revision: u64,
}

impl Default for Chunk {
    fn default() -> Self {
        Self {
            octree: FixedDepthOctree::new(CHUNK_EDGE_LENGTH.ilog2() as u8, EMPTY_VOXEL_ID)
                .expect("fixed chunk depth fits u32 path node IDs"),
            read_only_svo: None,
            local_atomic_voxel_data: HashMap::new(),
            solid_count: 0,
            occupancy: Default::default(),
            installation_revision: 0,
            content_revision: 0,
        }
    }
}

/// Stable immutable observation of one loaded Chunk.
#[derive(Clone, Copy)]
pub struct LocalCoordinateChunkView<'a> {
    pub position: IVec3,
    pub revision: u64,
    pub(crate) coordinate_installation: Option<super::CoordinateIncarnation>,
    pub(crate) installation_revision: u64,
    pub svo: &'a Arc<BreadthFirstLosslessSvo<AtomicVoxel>>,
}

/// Stable domain identity attached to a local-coordinate entity.
#[derive(Component, Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[component(on_insert = super::world_interaction::clear_incarnation)]
pub struct LocalCoordinateIdentity(pub LocalCoordinateId);

/// The complete authoritative voxel state for one Bevy entity.
#[derive(Component, Default)]
#[component(on_insert = super::world_interaction::clear_incarnation)]
#[require(LocalCoordinateTransform)]
pub struct LocalCoordinate {
    /// Exact installation evidence is lazily bound by the local control plane.
    pub(super) incarnation: Option<super::world_interaction::CoordinateIncarnation>,
    /// Loaded primitive data partitioned by chunk coordinate, including empty chunks.
    pub(crate) chunks: HashMap<IVec3, Chunk>,
    /// Fill-weighted center of the owned chunks in local-coordinate space.
    pub center_of_mass: Vec3,
    /// Incremental aggregates of the same Chunk-fill weighting as center_of_mass.
    pub(super) weighted_chunk_centers: [f64; 3],
    pub(super) total_solid_voxels: u64,
    /// Primitive chunk changes not yet observed by an owning runtime.
    pub(crate) changed_chunks: HashSet<IVec3>,
    /// Chunk changes not yet consumed by the private physics derivation.
    pub(crate) physics_dirty_chunks: HashSet<IVec3>,
    /// Monotonic revision of this local coordinate's authoritative voxel contents.
    pub content_revision: u64,
}
