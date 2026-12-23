//! Immutable surface samples. No entity, material, device, or live pose enters the cache.
use super::ParticleSettings;
use bevy::{
    ecs::system::SystemParam,
    mesh::{PrimitiveTopology, VertexAttributeValues},
    prelude::*,
    render::{render_resource::ShaderType, renderer::RenderDevice},
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use bytemuck::{Pod, Zeroable};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone, Copy, PartialEq, Pod, Zeroable, ShaderType)]
#[repr(C)]
pub(super) struct Vertex {
    pub position: Vec4,
    pub joints: UVec4,
    pub weights: Vec4,
}

#[derive(Clone, Copy, Pod, Zeroable, ShaderType)]
#[repr(C)]
pub(super) struct Sample {
    pub triangle: UVec4,
    pub barycentric_layer: Vec4,
    pub scatter_phase: Vec4,
}

#[derive(PartialEq)]
pub(super) struct Geometry {
    pub(super) vertices: Vec<Vertex>,
    indices: Vec<u32>,
    skinned: bool,
}

impl Geometry {
    fn read(mesh: &Mesh) -> Result<Self, String> {
        if mesh.primitive_topology() != PrimitiveTopology::TriangleList
            || mesh.try_has_morph_targets().map_err(|e| e.to_string())?
        {
            return Err("Particle baking requires a triangle list without morph targets".into());
        }
        let attribute = |key| mesh.try_attribute_option(key).map_err(|e| e.to_string());
        let Some(VertexAttributeValues::Float32x3(positions)) =
            attribute(Mesh::ATTRIBUTE_POSITION)?
        else {
            return Err("Particle mesh needs uncompressed Float32x3 positions".into());
        };
        let count =
            u32::try_from(positions.len()).map_err(|_| "Too many particle source vertices")?;
        let skin =
            match (
                attribute(Mesh::ATTRIBUTE_JOINT_INDEX)?,
                attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)?,
            ) {
                (None, None) => None,
                (
                    Some(VertexAttributeValues::Uint16x4(joints)),
                    Some(VertexAttributeValues::Float32x4(weights)),
                ) if joints.len() == positions.len() && weights.len() == positions.len() => {
                    Some((joints, weights))
                }
                _ => return Err(
                    "Particle skin needs one Uint16x4 joint and Float32x4 weight tuple per vertex"
                        .into(),
                ),
            };
        let mut vertices = Vec::with_capacity(positions.len());
        for (i, &point) in positions.iter().enumerate() {
            let position = Vec3::from(point).extend(1.0);
            let (joints, weights) = match skin {
                Some((j, w)) => (UVec4::from(j[i].map(u32::from)), Vec4::from(w[i])),
                None => (UVec4::ZERO, Vec4::X),
            };
            let sum = weights.element_sum();
            if !position.is_finite()
                || weights.min_element() < 0.0
                || !sum.is_finite()
                || sum <= 0.0
            {
                return Err(format!(
                    "Invalid particle mesh position or joint weights at vertex {i}"
                ));
            }
            vertices.push(Vertex {
                position,
                joints,
                weights: weights / sum,
            });
        }
        let indices: Vec<_> = match mesh.try_indices_option().map_err(|e| e.to_string())? {
            Some(indices) => indices.iter().map(|i| i as u32).collect(),
            None => (0..count).collect(),
        };
        if !indices.len().is_multiple_of(3) || indices.iter().any(|i| *i >= count) {
            return Err("Invalid particle mesh triangle indices".into());
        }
        Ok(Self {
            vertices,
            indices,
            skinned: skin.is_some(),
        })
    }

    fn distribution(&self) -> Result<Vec<f64>, String> {
        let mut total = 0.0;
        let mut areas = Vec::with_capacity(self.indices.len() / 3);
        for &[a, b, c] in self.indices.as_chunks::<3>().0 {
            let [a, b, c] =
                [a, b, c].map(|i| self.vertices[i as usize].position.truncate().as_dvec3());
            total += (b - a).cross(c - a).length() * 0.5;
            areas.push(total);
        }
        if !total.is_finite() || total <= 0.0 {
            return Err("Particle mesh has no finite nonzero surface area".into());
        }
        Ok(areas)
    }
}

/// Samples bind to three *vertex indices*, not an interpolated set of joint weights.
/// The GPU skins each corner before evaluating its barycentric contribution.
pub struct ParticleMesh {
    pub(super) source: Geometry,
    area: f64,
    seed: u64,
    pub(super) samples: Vec<Sample>,
}

impl ParticleMesh {
    pub fn bake(mesh: &Mesh, count: u32, seed: u64) -> Result<Self, String> {
        let source = Geometry::read(mesh)?;
        let areas = source.distribution()?;
        Self::sample(source, &areas, count, seed)
    }

    /// Stable surface attachments for consumers that do not need the GPU packing.
    pub fn anchors(&self) -> impl ExactSizeIterator<Item = ([u32; 3], Vec3)> + '_ {
        self.samples.iter().map(|s| {
            (
                s.triangle.truncate().to_array(),
                s.barycentric_layer.truncate(),
            )
        })
    }

    fn sample(source: Geometry, areas: &[f64], count: u32, seed: u64) -> Result<Self, String> {
        if count == 0 {
            return Err("Particle mesh sample count must be positive".into());
        }
        let area = *areas.last().expect("validated nonempty surface");
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(count as usize)
            .map_err(|e| e.to_string())?;
        for _ in 0..count {
            let distance = (rng.random::<f64>() * area).min(area.next_down());
            let face = areas.partition_point(|end| *end <= distance);
            let [a, b, c] = source.indices.as_chunks::<3>().0[face];
            let root = rng.random::<f32>().sqrt();
            let v = root * rng.random::<f32>();
            let scatter = *rng.random::<Dir3>() * rng.random::<f32>().cbrt();
            samples.push(Sample {
                triangle: UVec4::new(a, b, c, 0),
                barycentric_layer: Vec4::new(1.0 - root, root - v, v, rng.random()),
                scatter_phase: scatter.extend(rng.random()),
            });
        }
        Ok(Self {
            source,
            area,
            seed,
            samples,
        })
    }

    pub(super) fn validate_binding(
        &self,
        mesh: &Mesh,
        joints: Option<usize>,
    ) -> Result<(), String> {
        if self.source != Geometry::read(mesh)? {
            return Err("Particle mesh changed during preparation".into());
        }
        if self.source.skinned != joints.is_some()
            || joints.is_some_and(|n| {
                self.source
                    .vertices
                    .iter()
                    .any(|v| v.joints.max_element() as usize >= n)
            })
        {
            return Err("Particle mesh joint indices do not match the bound skin".into());
        }
        Ok(())
    }
}

#[derive(Resource, Default, Clone)]
pub(super) struct BakeCache(VecDeque<Arc<ParticleMesh>>);

#[derive(Component)]
pub struct BakedParticleModel(pub(super) Vec<(AssetId<Mesh>, Arc<ParticleMesh>)>);

/// Owned by one pending model request. Dropping the request cancels publication.
pub struct ParticleBake(Task<Result<BakedParticleModel, String>>);

#[derive(SystemParam)]
pub struct ParticleBaker<'w> {
    meshes: Res<'w, Assets<Mesh>>,
    cache: ResMut<'w, BakeCache>,
    settings: Res<'w, ParticleSettings>,
    device: Res<'w, RenderDevice>,
}

impl ParticleBaker<'_> {
    /// Call after scene dependencies load, before replacing the active model.
    pub fn prepare(
        &mut self,
        scene: &World,
        pending: &mut Option<ParticleBake>,
    ) -> Result<Option<BakedParticleModel>, String> {
        let config = self.settings.0;
        if let Some(bake) = pending {
            let Some(result) = check_ready(&mut bake.0) else {
                return Ok(None);
            };
            *pending = None;
            let model = result?;
            let mut hits = 0;
            let mut samples = 0;
            for (_, mesh) in &model.0 {
                samples += mesh.samples.len();
                if let Some(index) = self.cache.0.iter().position(|old| Arc::ptr_eq(old, mesh)) {
                    self.cache.0.remove(index);
                    hits += 1;
                }
                self.cache.0.push_front(mesh.clone());
                self.cache.0.truncate(config.cache_meshes);
            }
            info!(
                "Particle surface prepared: primitives={}, samples={samples}, cache_hits={hits}",
                model.0.len()
            );
            return Ok(Some(model));
        }
        let mut inputs = Vec::new();
        for entity in scene.iter_entities() {
            if let Some(handle) = entity.get::<Mesh3d>() {
                let mesh = self
                    .meshes
                    .get(&handle.0)
                    .ok_or("Missing particle source mesh")?;
                inputs.push((handle.0.clone(), mesh.clone()));
            }
        }
        if inputs.is_empty() || inputs.len() > config.count as usize {
            return Err(
                "Particle baking needs a nonempty model and at least one sample per primitive"
                    .into(),
            );
        }
        // World iteration order is not a stable glTF primitive order. Keep the
        // budget rounding and equal-depth tie break tied to the subasset path.
        inputs.sort_by_cached_key(|(h, _)| h.path().map(ToString::to_string));
        let mut cache = self.cache.0.clone();
        let limits = self.device.limits();
        let capacity = limits
            .max_buffer_size
            .min(u64::from(limits.max_storage_buffer_binding_size));
        if u64::from(config.count) * size_of::<super::gpu::ParticleState>() as u64 > capacity
            || config.count.div_ceil(super::WORKGROUP) > limits.max_compute_workgroups_per_dimension
        {
            return Err("Particle draw batch exceeds device storage or dispatch limits".into());
        }
        let task = AsyncComputeTaskPool::get().spawn(async move {
            // Compare actual inputs, not paths or transient asset IDs. Reloading the
            // same GLB after its handles expire can still reuse a completed bake.
            let mut sources = Vec::new();
            let mut total = 0.0;
            for (handle, mesh) in inputs {
                let geometry = Geometry::read(&mesh)?;
                let (area, areas) = if let Some(hit) = cache.iter().find(|m| m.source == geometry) {
                    (hit.area, None)
                } else {
                    let areas = geometry.distribution()?;
                    (
                        *areas.last().expect("validated nonempty surface"),
                        Some(areas),
                    )
                };
                total += area;
                sources.push((handle.id(), geometry, areas, area));
            }
            // Cumulative rounding preserves the exact model budget across materials.
            let remaining = config.count - sources.len() as u32;
            let mut cumulative = 0.0;
            let mut assigned = 0;
            let mut model = Vec::with_capacity(sources.len());
            for (id, geometry, areas, area) in sources {
                cumulative += area;
                let end = (cumulative / total * f64::from(remaining)).round() as u32;
                let count = 1 + (end - assigned);
                assigned = end;
                let stride = size_of::<Sample>();
                let threads = count.max(geometry.vertices.len() as u32);
                if u64::from(count) * stride as u64 > capacity
                    || size_of_val(geometry.vertices.as_slice()) as u64 > capacity
                    || threads.div_ceil(super::WORKGROUP)
                        > limits.max_compute_workgroups_per_dimension
                {
                    return Err("Particle surface exceeds device storage or dispatch limits".into());
                }
                let baked = if let Some(found) = cache.iter().find(|m| {
                    m.seed == config.seed
                        && m.samples.len() == count as usize
                        && m.source == geometry
                }) {
                    found.clone()
                } else {
                    let areas = match areas {
                        Some(a) => a,
                        None => geometry.distribution()?,
                    };
                    let mesh =
                        Arc::new(ParticleMesh::sample(geometry, &areas, count, config.seed)?);
                    cache.push_front(mesh.clone());
                    mesh
                };
                model.push((id, baked));
            }
            Ok(BakedParticleModel(model))
        });
        *pending = Some(ParticleBake(task));
        Ok(None)
    }
}
