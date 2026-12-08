use std::path::Path;

use bevy::{
    asset::{DependencyLoadState, LoadState, RecursiveDependencyLoadState},
    ecs::system::SystemParam,
    gltf::{Gltf, GltfLoaderSettings, convert_coordinates::GltfConvertCoordinates},
    prelude::*,
    world_serialization::{WorldAsset, WorldAssetRoot},
};
use roundo_infrastructure::user_config::ClientCharacterSettingsConfig;
use roundo_rendering::SkeletonDebug;

use crate::launcher::config_store::ClientConfigStore;

use super::{
    LocalControl, LocalSpawnError,
    action_debug::ActionFrameTint,
    animation::{CharacterAnimationGraph, bind_character_animation},
};

#[derive(Component)]
pub(super) struct LocalCharacterModel;

#[derive(Resource)]
pub(in crate::launcher) struct AvatarModelSelection {
    pub(in crate::launcher) active: Option<ActiveAvatarModel>,
    pub(in crate::launcher) pending: Option<PendingAvatarModel>,
    pub(in crate::launcher) error: Option<String>,
}

pub(in crate::launcher) struct ActiveAvatarModel {
    pub(in crate::launcher) id: String,
    entity: Entity,
    pub(super) player: Entity,
}

pub(in crate::launcher) struct PendingAvatarModel {
    pub(in crate::launcher) id: String,
    phase: AvatarLoadPhase,
}

enum AvatarLoadPhase {
    Loading(Handle<Gltf>),
    Instantiating(Entity),
}

impl AvatarModelSelection {
    pub(in crate::launcher) fn request(
        &mut self,
        id: &str,
        config: &ClientCharacterSettingsConfig,
        server: &AssetServer,
        commands: &mut Commands,
    ) -> Result<(), String> {
        let model = config
            .models
            .get(id)
            .ok_or_else(|| format!("Avatar model `{id}` is not registered."))?;
        let active = self
            .active
            .as_ref()
            .ok_or("The local avatar is not ready.")?;
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.id == id)
        {
            return Ok(());
        }
        if let Some(PendingAvatarModel {
            phase: AvatarLoadPhase::Instantiating(entity),
            ..
        }) = self.pending.take()
        {
            commands.entity(entity).despawn();
        }
        self.error = None;
        if active.id != id {
            self.pending = Some(PendingAvatarModel {
                id: id.to_owned(),
                phase: AvatarLoadPhase::Loading(load_model(server, &model.path)),
            });
        }
        Ok(())
    }

    pub(super) fn stage(
        &mut self,
        commands: &mut Commands,
        character: Entity,
        transform: Transform,
        model: PreparedAvatarModel,
    ) {
        let pending = self
            .pending
            .as_mut()
            .expect("prepared avatar has a request");
        assert!(matches!(pending.phase, AvatarLoadPhase::Loading(_)));
        let entity = commands
            .spawn((
                Name::new("Local Character Model"),
                model.scene,
                model.animation,
                transform,
                Visibility::Hidden,
                ChildOf(character),
            ))
            .observe(bind_character_animation)
            .id();
        pending.phase = AvatarLoadPhase::Instantiating(entity);
    }

    pub(super) fn finish(
        &mut self,
        entity: Entity,
        binding: Result<Entity, String>,
        commands: &mut Commands,
    ) {
        let pending = self.pending.take().expect("ready avatar has a request");
        assert!(matches!(pending.phase, AvatarLoadPhase::Instantiating(model) if model == entity));
        let player = match binding {
            Ok(player) => player,
            Err(error) => {
                let message = format!("Cannot bind avatar `{}`: {error}", pending.id);
                error!("{message}");
                commands.entity(entity).despawn();
                if self.active.is_none() {
                    commands.insert_resource(LocalSpawnError(message.clone()));
                }
                self.error = Some(message);
                return;
            }
        };
        if let Some(old) = self.active.replace(ActiveAvatarModel {
            id: pending.id,
            entity,
            player,
        }) {
            commands.entity(old.entity).despawn();
        }
        commands.entity(entity).insert((
            LocalCharacterModel,
            SkeletonDebug::default(),
            ActionFrameTint::default(),
        ));
    }
}

pub(super) fn begin_avatar_session(
    mut commands: Commands,
    server: Res<AssetServer>,
    config: Res<ClientConfigStore>,
) {
    let settings = &config.settings().character;
    let model = &settings.models[&settings.default_model];
    commands.insert_resource(AvatarModelSelection {
        active: None,
        pending: Some(PendingAvatarModel {
            id: settings.default_model.clone(),
            phase: AvatarLoadPhase::Loading(load_model(&server, &model.path)),
        }),
        error: None,
    });
}

pub(super) fn prepare_avatar_switch(
    mut commands: Commands,
    control: Res<LocalControl>,
    mut selection: ResMut<AvatarModelSelection>,
    models: Query<(&ChildOf, &Transform), With<LocalCharacterModel>>,
    mut assets: CharacterModelAssets,
) {
    if *control == LocalControl::Loading {
        return;
    }
    let active = selection
        .active
        .as_ref()
        .expect("running session has an avatar");
    let (owner, transform) = models
        .get(active.entity)
        .expect("active avatar belongs to the character");
    match assets.prepare(&selection) {
        Ok(Some(model)) => selection.stage(&mut commands, owner.parent(), *transform, model),
        Ok(None) => {}
        Err(message) => {
            error!("{message}");
            selection.pending = None;
            selection.error = Some(message);
        }
    }
}

fn load_model(server: &AssetServer, path: &Path) -> Handle<Gltf> {
    server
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
        .load(path.to_path_buf())
}

pub(super) struct PreparedAvatarModel {
    scene: WorldAssetRoot,
    animation: CharacterAnimationGraph,
}

#[derive(SystemParam)]
pub(super) struct CharacterModelAssets<'w> {
    config: Res<'w, ClientConfigStore>,
    server: Res<'w, AssetServer>,
    models: Res<'w, Assets<Gltf>>,
    scenes: Res<'w, Assets<WorldAsset>>,
    clips: ResMut<'w, Assets<AnimationClip>>,
    graphs: ResMut<'w, Assets<AnimationGraph>>,
}

impl CharacterModelAssets<'_> {
    pub(super) fn prepare(
        &mut self,
        selection: &AvatarModelSelection,
    ) -> Result<Option<PreparedAvatarModel>, String> {
        let Some(PendingAvatarModel {
            phase: AvatarLoadPhase::Loading(handle),
            ..
        }) = &selection.pending
        else {
            return Ok(None);
        };
        let path = handle.path().expect("character model is a file asset");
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
            | Some((_, _, RecursiveDependencyLoadState::Failed(error))) => Err(format!(
                "Cannot load the character scene from {path}: {error}"
            )),
            Some((LoadState::Loaded, _, RecursiveDependencyLoadState::Loaded)) => {
                let world = self.scenes.get(scene).expect("loaded character scene");
                let animation = CharacterAnimationGraph::build(
                    model,
                    world,
                    &self.config.settings().character,
                    &mut self.clips,
                    &mut self.graphs,
                )
                .map_err(|error| format!("Cannot animate character model {path}: {error}"))?;
                Ok(Some(PreparedAvatarModel {
                    scene: WorldAssetRoot(scene.clone()),
                    animation,
                }))
            }
            _ => Ok(None),
        }
    }
}
