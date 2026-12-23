//! An avatar is one visual object, with a separate GPU simulation per live primitive.
mod avatar;
mod bake;
mod gpu;

pub use avatar::{
    AvatarVisualAssets, AvatarVisualLoad, AvatarVisualPlugin, AvatarVisualReady,
    PreparedAvatarVisual,
};
use bake::BakedParticleModel;
pub use bake::ParticleMesh;
use bevy::{
    camera::visibility::{RenderLayers, VisibilitySystems},
    ecs::system::SystemParam,
    mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    prelude::*,
    render::{Extract, ExtractSchedule, RenderApp},
};
use roundo_user_config::ParticleConfig;
use std::{collections::BTreeMap, sync::Arc};

// Must match skin, advance and order_particles in the two particle shaders.
const WORKGROUP: u32 = 64;

#[derive(Resource)]
struct ParticleSettings(ParticleConfig);

pub(super) struct ParticlePlugin;

impl Plugin for ParticlePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<bake::BakeCache>().add_systems(
            PostUpdate,
            advance_assembly.after(VisibilitySystems::VisibilityPropagate),
        );
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .init_resource::<Frame>()
                .add_systems(ExtractSchedule, extract);
            gpu::install(render);
        }
    }
}

#[derive(Component)]
struct Surface {
    owner: Entity,
    ordinal: usize,
    mesh: Arc<ParticleMesh>,
    layers: RenderLayers,
}

#[derive(Component)]
struct Assemble(Timer);

#[derive(SystemParam)]
struct ParticleBinder<'w, 's> {
    settings: Res<'w, ParticleSettings>,
    children: Query<'w, 's, &'static Children>,
    models: Query<'w, 's, &'static BakedParticleModel>,
    primitives: Query<
        'w,
        's,
        (
            &'static Mesh3d,
            Option<&'static SkinnedMesh>,
            Option<&'static MeshMaterial3d<StandardMaterial>>,
            Option<&'static RenderLayers>,
        ),
    >,
    transforms: Query<'w, 's, (), With<Transform>>,
    poses: Res<'w, Assets<SkinnedMeshInverseBindposes>>,
    meshes: Res<'w, Assets<Mesh>>,
    materials: Res<'w, Assets<StandardMaterial>>,
}

impl ParticleBinder<'_, '_> {
    /// Validate the whole instantiated scene before publishing any particle surfaces.
    pub fn bind(&self, root: Entity, commands: &mut Commands) -> Result<(), String> {
        let mut pending = self
            .models
            .get(root)
            .map_err(|_| "Missing particle bake")?
            .0
            .iter()
            .cloned()
            .enumerate()
            .collect::<Vec<_>>();
        let mut surfaces = Vec::new();
        for entity in self.children.iter_descendants(root) {
            let Ok((mesh, skin, material, layers)) = self.primitives.get(entity) else {
                continue;
            };
            let index = pending
                .iter()
                .position(|(_, (id, _))| *id == mesh.0.id())
                .ok_or("Unexpected mesh in instantiated particle model")?;
            let (ordinal, (_, baked)) = pending.swap_remove(index);
            let source = self
                .meshes
                .get(&mesh.0)
                .ok_or("Missing particle source mesh")?;
            baked.validate_binding(source, skin.map(|s| s.joints.len()))?;
            if let Some(skin) = skin {
                let poses = self
                    .poses
                    .get(&skin.inverse_bindposes)
                    .ok_or("Missing inverse bind poses")?;
                if skin.joints.len() != poses.len()
                    || !skin.joints.iter().all(|j| self.transforms.contains(*j))
                {
                    return Err("Incomplete particle skin binding".into());
                }
            }
            let material = material
                .and_then(|m| self.materials.get(&m.0))
                .ok_or("Missing particle base material")?;
            if material.base_color_texture.is_some() {
                return Err("Particle avatars require untextured base colors".into());
            }
            surfaces.push((
                entity,
                mesh.0.path(),
                Surface {
                    owner: root,
                    ordinal,
                    mesh: baked,
                    layers: layers.cloned().unwrap_or_default(),
                },
            ));
        }
        if !pending.is_empty() {
            return Err("Missing primitive in instantiated particle model".into());
        }
        // Keep material handles, joint entities and inherited visibility intact for
        // the existing tint, skeleton and camera systems. Do not mutate shared assets.
        for (entity, path, surface) in surfaces {
            debug!(
                "Binding particle surface: root={root}, primitive={entity}, ordinal={}, mesh={path:?}, samples={}",
                surface.ordinal,
                surface.mesh.samples.len()
            );
            commands
                .entity(entity)
                .insert((surface, RenderLayers::none()));
        }
        commands
            .entity(root)
            .remove::<BakedParticleModel>()
            .insert((
                crate::VisualIntegrity::DISPERSED,
                Assemble(Timer::from_seconds(
                    self.settings.0.assembly_seconds,
                    TimerMode::Once,
                )),
            ));
        Ok(())
    }
}

fn advance_assembly(
    mut commands: Commands,
    time: Res<Time>,
    mut roots: Query<(
        Entity,
        &InheritedVisibility,
        &mut Assemble,
        &mut crate::VisualIntegrity,
    )>,
) {
    for (entity, visible, mut transition, mut integrity) in &mut roots {
        // An external writer takes control, including while the avatar is hidden.
        if integrity.is_changed() && !integrity.is_added() {
            commands.entity(entity).remove::<Assemble>();
            continue;
        }
        if !visible.get() {
            continue;
        }
        let timer = transition.0.tick(time.delta());
        *integrity = crate::VisualIntegrity::try_from(timer.fraction()).expect("normalized timer");
        if timer.is_finished() {
            commands.entity(entity).remove::<Assemble>();
        }
    }
}

// Root and primitive include their Bevy generations. The bake ordinal orders
// equal-depth samples independently of ECS allocation and HashMap iteration.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
struct SurfaceKey {
    root: Entity,
    ordinal: usize,
    primitive: Entity,
}

#[derive(Resource, Default)]
struct Frame(BTreeMap<SurfaceKey, Instance>);

impl Frame {
    fn visible<'a>(
        &'a self,
        layers: &'a RenderLayers,
    ) -> impl Iterator<Item = (&'a SurfaceKey, &'a Instance)> + Clone {
        self.0
            .iter()
            .filter(move |(_, i)| i.layers.intersects(layers))
    }
}

struct Instance {
    mesh: Arc<ParticleMesh>,
    layers: RenderLayers,
    matrices: Vec<Mat4>,
    parameters: gpu::Parameters,
}

fn extract(
    mut frame: ResMut<Frame>,
    time: Extract<Res<Time>>,
    settings: Extract<Res<ParticleSettings>>,
    surfaces: Extract<
        Query<(
            Entity,
            &Surface,
            &InheritedVisibility,
            &GlobalTransform,
            Option<&SkinnedMesh>,
            &MeshMaterial3d<StandardMaterial>,
        )>,
    >,
    roots: Extract<Query<(&crate::VisualIntegrity, &InheritedVisibility)>>,
    transforms: Extract<Query<&GlobalTransform>>,
    poses: Extract<Res<Assets<SkinnedMeshInverseBindposes>>>,
    materials: Extract<Res<Assets<StandardMaterial>>>,
) {
    frame.0.clear();
    for (entity, surface, visibility, transform, skin, material) in &surfaces {
        if !visibility.get() {
            continue;
        }
        let (&integrity, root_visibility) = roots
            .get(surface.owner)
            .expect("particle surface must have a live owner");
        if !root_visibility.get() {
            continue;
        }
        let color = materials
            .get(&material.0)
            .expect("bound particle material")
            .base_color
            .to_linear();
        // Bevy's skin matrices already map bind-space vertices into world space.
        // Applying the mesh transform again would double the avatar's motion.
        let (matrices, center) = if let Some(skin) = skin {
            let inverse = poses
                .get(&skin.inverse_bindposes)
                .expect("bound inverse poses");
            assert_eq!(inverse.len(), skin.joints.len());
            let mut center = Vec3::ZERO;
            let mut matrices = Vec::with_capacity(inverse.len());
            for (&entity, pose) in skin.joints.iter().zip(inverse.iter()) {
                let joint = transforms.get(entity).expect("bound particle joint");
                center += joint.translation();
                matrices.push(joint.to_matrix() * *pose);
            }
            (matrices, center / skin.joints.len() as f32)
        } else {
            (vec![transform.to_matrix()], transform.translation())
        };
        frame.0.insert(
            SurfaceKey {
                root: surface.owner,
                ordinal: surface.ordinal,
                primitive: entity,
            },
            Instance {
                mesh: surface.mesh.clone(),
                layers: surface.layers.clone(),
                matrices,
                parameters: gpu::Parameters::new(&settings.0, &time, integrity, center, color),
            },
        );
    }
}
