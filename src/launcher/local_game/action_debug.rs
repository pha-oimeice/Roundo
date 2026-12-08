use bevy::{
    color::palettes::css::{DARK_BLUE, DARK_RED},
    prelude::*,
};
use roundo_creature::{ActionPhase, CommittedActions};
use roundo_rendering::LocalCreatureDebugVisual;

#[derive(Component, Default)]
pub(super) struct ActionFrameTint {
    applied: Option<ActionPhase>,
    original_materials: Vec<(Entity, Handle<StandardMaterial>)>,
}

#[derive(Resource)]
pub(super) struct ActionFrameMaterials {
    windup: Handle<StandardMaterial>,
    active: Handle<StandardMaterial>,
    recovery: Handle<StandardMaterial>,
}

impl FromWorld for ActionFrameMaterials {
    fn from_world(world: &mut World) -> Self {
        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
        let mut unlit = |base_color| {
            materials.add(StandardMaterial {
                base_color,
                unlit: true,
                fog_enabled: false,
                cull_mode: None,
                ..Default::default()
            })
        };
        Self {
            windup: unlit(Color::Srgba(DARK_RED)),
            active: unlit(Color::WHITE),
            recovery: unlit(Color::Srgba(DARK_BLUE)),
        }
    }
}

pub(super) fn sync_action_frame_tint(
    mut models: Query<(Entity, &ChildOf, &mut ActionFrameTint)>,
    characters: Query<(&LocalCreatureDebugVisual, &CommittedActions)>,
    children: Query<&Children>,
    mut meshes: Query<&mut MeshMaterial3d<StandardMaterial>>,
    materials: Res<ActionFrameMaterials>,
) {
    for (model, owner, mut tint) in &mut models {
        let (debug, actions) = characters
            .get(owner.parent())
            .expect("local avatar tint has a live character owner");
        // The model can show one color. Prefer Dash visually without hiding
        // the concurrent ground frame from other consumers.
        let phase = if debug.enabled {
            actions
                .dash
                .or_else(|| actions.ground.map(ActionPhase::from))
        } else {
            None
        };
        if tint.applied == phase {
            continue;
        }
        let material = match phase {
            None => None,
            Some(ActionPhase::Windup) => Some(&materials.windup),
            Some(ActionPhase::Active) => Some(&materials.active),
            Some(ActionPhase::Recovery) => Some(&materials.recovery),
        };
        if let Some(material) = material {
            if tint.applied.is_none() {
                // Only swap instance handles. Imported assets may be shared by other models.
                tint.original_materials
                    .extend(children.iter_descendants(model).filter_map(|entity| {
                        meshes
                            .get(entity)
                            .ok()
                            .map(|material| (entity, material.0.clone()))
                    }));
            }
            for &(entity, _) in &tint.original_materials {
                meshes
                    .get_mut(entity)
                    .expect("active avatar primitive retained its material")
                    .0 = material.clone();
            }
        } else {
            for (entity, original) in tint.original_materials.drain(..) {
                meshes
                    .get_mut(entity)
                    .expect("active avatar primitive retained its material")
                    .0 = original;
            }
        }
        tint.applied = phase;
    }
}
