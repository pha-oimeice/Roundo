use bevy::{ecs::system::SystemParam, prelude::*};
use roundo_infrastructure::user_config::ClientCharacterSettingsConfig;
use roundo_rendering::{AvatarVisualAssets, AvatarVisualLoad, PreparedAvatarVisual, SkeletonDebug};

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
    Loading(AvatarVisualLoad),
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
                phase: AvatarLoadPhase::Loading(AvatarVisualLoad::start(server, &model.path)),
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
                model.visual,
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
            phase: AvatarLoadPhase::Loading(AvatarVisualLoad::start(&server, &model.path)),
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
    match assets.prepare(&mut selection) {
        Ok(Some(model)) => selection.stage(&mut commands, owner.parent(), *transform, model),
        Ok(None) => {}
        Err(message) => {
            error!("{message}");
            selection.pending = None;
            selection.error = Some(message);
        }
    }
}

pub(super) struct PreparedAvatarModel {
    visual: PreparedAvatarVisual,
    animation: CharacterAnimationGraph,
}

#[derive(SystemParam)]
pub(super) struct CharacterModelAssets<'w> {
    config: Res<'w, ClientConfigStore>,
    visuals: AvatarVisualAssets<'w>,
    clips: ResMut<'w, Assets<AnimationClip>>,
    graphs: ResMut<'w, Assets<AnimationGraph>>,
}

impl CharacterModelAssets<'_> {
    pub(super) fn prepare(
        &mut self,
        selection: &mut AvatarModelSelection,
    ) -> Result<Option<PreparedAvatarModel>, String> {
        let Some(PendingAvatarModel {
            phase: AvatarLoadPhase::Loading(load),
            id,
        }) = &mut selection.pending
        else {
            return Ok(None);
        };
        let Some((model, world, visual)) = self.visuals.prepare(load)? else {
            return Ok(None);
        };
        let animation = CharacterAnimationGraph::build(
            model,
            world,
            &self.config.settings().character,
            &mut self.clips,
            &mut self.graphs,
        )
        .map_err(|error| format!("Cannot animate character model `{id}`: {error}"))?;
        Ok(Some(PreparedAvatarModel { visual, animation }))
    }
}
