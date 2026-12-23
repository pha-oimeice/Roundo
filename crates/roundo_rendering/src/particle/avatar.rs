//! The host chooses an asset and commits a ready instance. Surface preparation,
//! warmup and binding are the same for all consumers of an avatar visual.
use super::{
    ParticleBinder, ParticlePlugin, ParticleSettings,
    bake::{BakedParticleModel, ParticleBake, ParticleBaker},
};
use bevy::{
    asset::{DependencyLoadState, LoadState, RecursiveDependencyLoadState},
    ecs::system::SystemParam,
    gltf::{Gltf, GltfLoaderSettings, convert_coordinates::GltfConvertCoordinates},
    prelude::*,
    world_serialization::{WorldAsset, WorldAssetRoot, WorldInstanceReady},
};
use roundo_user_config::{ClientSettingsConfig, ParticleConfig};
use std::path::{Path, PathBuf};

pub struct AvatarVisualPlugin<S: States> {
    particles: ParticleConfig,
    paths: Vec<PathBuf>,
    idle: S,
}

impl<S: States> AvatarVisualPlugin<S> {
    pub fn new(settings: &ClientSettingsConfig, idle: S) -> Self {
        let models = &settings.character.models;
        let default = &settings.character.default_model;
        // Pop the default last so it remains most recently used in a small cache.
        let paths = std::iter::once(models[default].path.clone())
            .chain(
                models
                    .iter()
                    .filter(|(id, _)| *id != default)
                    .map(|(_, m)| m.path.clone()),
            )
            .collect();
        Self {
            particles: settings.rendering.particles,
            paths,
            idle,
        }
    }
}

impl<S: States> Plugin for AvatarVisualPlugin<S> {
    fn build(&self, app: &mut App) {
        app.insert_resource(ParticleSettings(self.particles))
            .add_plugins(ParticlePlugin)
            .add_observer(bind_avatar);
        if self.particles.prewarm {
            app.insert_resource(Prewarm {
                paths: self.paths.clone(),
                loading: None,
            })
            .add_systems(Update, prewarm.run_if(in_state(self.idle.clone())))
            .add_systems(OnExit(self.idle.clone()), |mut warm: ResMut<Prewarm>| {
                warm.loading = None;
            });
        }
    }
}

/// The request owns both the source handle and its in-flight bake. Superseding
/// the request drops both; no background task can publish into a later request.
pub struct AvatarVisualLoad {
    handle: Handle<Gltf>,
    bake: Option<ParticleBake>,
}

impl AvatarVisualLoad {
    pub fn start(server: &AssetServer, path: &Path) -> Self {
        let handle = server
            .load_builder()
            .with_settings(|settings: &mut GltfLoaderSettings| {
                settings.load_animations = true;
                settings.load_cameras = false;
                settings.load_lights = false;
                settings.convert_coordinates = Some(GltfConvertCoordinates {
                    rotate_scene_entity: true,
                    ..Default::default()
                });
            })
            .load(path.to_path_buf());
        Self { handle, bake: None }
    }
}

#[derive(Bundle)]
pub struct PreparedAvatarVisual {
    scene: WorldAssetRoot,
    particles: BakedParticleModel,
}

#[derive(SystemParam)]
pub struct AvatarVisualAssets<'w> {
    server: Res<'w, AssetServer>,
    models: Res<'w, Assets<Gltf>>,
    scenes: Res<'w, Assets<WorldAsset>>,
    baker: ParticleBaker<'w>,
}

impl AvatarVisualAssets<'_> {
    pub fn prepare(
        &mut self,
        request: &mut AvatarVisualLoad,
    ) -> Result<Option<(&Gltf, &WorldAsset, PreparedAvatarVisual)>, String> {
        let handle = &request.handle;
        let path = handle.path().expect("avatar is a file asset");
        if let Some(LoadState::Failed(error)) = self.server.get_load_state(handle.id()) {
            return Err(format!("Cannot load {path}: {error}"));
        }
        let Some(model) = self.models.get(handle) else {
            return Ok(None);
        };
        let scene = model
            .default_scene
            .as_ref()
            .ok_or_else(|| format!("Character model {path} does not declare a default scene."))?;
        match self.server.get_load_states(scene.id()) {
            Some((LoadState::Failed(error), _, _))
            | Some((_, DependencyLoadState::Failed(error), _))
            | Some((_, _, RecursiveDependencyLoadState::Failed(error))) => {
                Err(format!("Cannot load character scene from {path}: {error}"))
            }
            Some((LoadState::Loaded, _, RecursiveDependencyLoadState::Loaded)) => {
                let world = self.scenes.get(scene).expect("loaded character scene");
                let Some(particles) = self
                    .baker
                    .prepare(&world.world, &mut request.bake)
                    .map_err(|error| format!("Cannot bake character model {path}: {error}"))?
                else {
                    return Ok(None);
                };
                Ok(Some((
                    model,
                    world,
                    PreparedAvatarVisual {
                        scene: WorldAssetRoot(scene.clone()),
                        particles,
                    },
                )))
            }
            _ => Ok(None),
        }
    }
}

/// Emitted on the staged root only after all primitives have been validated.
/// On error the caller can discard that root without touching its active avatar.
#[derive(EntityEvent)]
pub struct AvatarVisualReady {
    pub entity: Entity,
    pub result: Result<(), String>,
}

fn bind_avatar(ready: On<WorldInstanceReady>, mut commands: Commands, binder: ParticleBinder) {
    if !binder.models.contains(ready.entity) {
        return;
    }
    let result = binder.bind(ready.entity, &mut commands);
    commands.trigger(AvatarVisualReady {
        entity: ready.entity,
        result,
    });
}

#[derive(Resource)]
struct Prewarm {
    paths: Vec<PathBuf>,
    loading: Option<AvatarVisualLoad>,
}

fn prewarm(mut warm: ResMut<Prewarm>, mut assets: AvatarVisualAssets) {
    let Prewarm { paths, loading } = &mut *warm;
    let Some(path) = paths.last() else { return };
    let request = loading.get_or_insert_with(|| AvatarVisualLoad::start(&assets.server, path));
    match assets.prepare(request) {
        Ok(None) => return,
        Ok(Some(_)) => info!("Particle bake ready: {}", path.display()),
        Err(error) => error!("Avatar particle prewarm failed: {error}"),
    }
    paths.pop();
    *loading = None;
}
