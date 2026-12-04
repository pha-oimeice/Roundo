use bevy::{
    asset::{LoadState, RecursiveDependencyLoadState},
    ecs::system::SystemParam,
    gltf::{Gltf, GltfLoaderSettings, convert_coordinates::GltfConvertCoordinates},
    prelude::*,
    world_serialization::{WorldAsset, WorldAssetRoot},
};

use crate::launcher::config_store::ClientConfigStore;

use super::animation::CharacterAnimationGraph;

#[derive(Component)]
pub(super) struct LocalCharacterModel;

#[derive(Resource)]
struct LocalCharacterModelAsset(Handle<Gltf>);

pub(super) fn load_character_model(
    mut commands: Commands,
    server: Res<AssetServer>,
    config: Res<ClientConfigStore>,
) {
    let model = server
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
        .load(config.settings().character.model.clone());
    commands.insert_resource(LocalCharacterModelAsset(model));
}

#[derive(SystemParam)]
pub(super) struct CharacterModelAssets<'w> {
    model: Res<'w, LocalCharacterModelAsset>,
    config: Res<'w, ClientConfigStore>,
    server: Res<'w, AssetServer>,
    models: Res<'w, Assets<Gltf>>,
    scenes: Res<'w, Assets<WorldAsset>>,
    clips: Res<'w, Assets<AnimationClip>>,
    graphs: ResMut<'w, Assets<AnimationGraph>>,
}

impl CharacterModelAssets<'_> {
    pub(super) fn prepare(
        &mut self,
    ) -> Result<Option<(WorldAssetRoot, CharacterAnimationGraph)>, String> {
        let handle = &self.model.0;
        let path = handle.path().expect("character model is a file asset");
        let Some(model) = self.models.get(handle) else {
            return match self.server.get_load_state(handle.id()) {
                Some(LoadState::Failed(error)) => Err(format!("Cannot load {path}: {error}")),
                _ => Ok(None),
            };
        };
        let scene = model
            .default_scene
            .as_ref()
            .ok_or_else(|| format!("Character model {path} does not declare a default scene."))?;
        match self.server.get_load_states(scene.id()) {
            Some((LoadState::Failed(error), _, _))
            | Some((_, _, RecursiveDependencyLoadState::Failed(error))) => Err(format!(
                "Cannot load the character scene from {path}: {error}"
            )),
            Some((LoadState::Loaded, _, RecursiveDependencyLoadState::Loaded)) => {
                let world = self.scenes.get(scene).expect("loaded character scene");
                let graph = CharacterAnimationGraph::build(
                    model,
                    world,
                    &self.config.settings().character.animations,
                    &self.clips,
                    &mut self.graphs,
                )
                .map_err(|error| format!("Cannot animate character model {path}: {error}"))?;
                Ok(Some((WorldAssetRoot(scene.clone()), graph)))
            }
            _ => Ok(None),
        }
    }
}
