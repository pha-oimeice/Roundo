//! Projects the local Creature's debug sight and focus into render objects.
use crate::{
    RenderMaterial, RenderMesh, RenderObject, RenderObjectId, RenderObjectSync, RenderObjects,
    RenderTransform, issue_render_object, remove_render_object, update_render_object_transform,
    update_render_object_visibility,
};
use bevy::prelude::{
    App, Component, Entity, IntoScheduleConfigs, Plugin, PostUpdate, Quat, Query, Ray3d, ResMut,
    Resource, Vec3,
};
use bevy::transform::TransformSystems;
use std::collections::{HashMap, HashSet};

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct LocalCreatureDebugVisual {
    pub enabled: bool,
    pub sight: Option<CreatureSightVisual>,
    pub focus: Option<CreatureSightVisual>,
}

#[derive(Clone, Copy, Debug)]
pub struct CreatureSightVisual {
    pub ray: Ray3d,
    pub distance: f32,
    pub marker_size: Option<f32>,
}

pub struct CreatureVisualPlugin;

impl Plugin for CreatureVisualPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CreatureVisualRegistry>().add_systems(
            PostUpdate,
            sync_creature_visuals
                .after(TransformSystems::Propagate)
                .before(RenderObjectSync),
        );
    }
}

#[derive(Clone, Copy)]
struct CreatureVisual {
    sight: SightObjects,
    focus: SightObjects,
}

#[derive(Clone, Copy)]
struct SightObjects {
    line: RenderObjectId,
    marker: RenderObjectId,
}

impl SightObjects {
    fn issue(objects: &mut RenderObjects, name: &str, material: RenderMaterial) -> Self {
        Self {
            line: issue_render_object(
                objects,
                RenderObject::new(
                    RenderMesh::sight_line(1.0),
                    material.clone(),
                    RenderTransform::IDENTITY,
                )
                .with_name(name)
                .with_visibility(false),
            ),
            marker: issue_render_object(
                objects,
                RenderObject::new(
                    RenderMesh::cuboid(Vec3::ONE),
                    material,
                    RenderTransform::IDENTITY,
                )
                .with_name(format!("{name} Marker"))
                .with_visibility(false),
            ),
        }
    }

    fn sync(self, objects: &mut RenderObjects, sight: Option<CreatureSightVisual>) {
        let line = sight.filter(|sight| sight.distance > 0.0);
        if let Some(sight) = line {
            let transform = RenderTransform::from_parts(
                sight.ray.origin,
                Quat::from_rotation_arc(Vec3::NEG_Z, *sight.ray.direction),
                Vec3::ONE.with_z(sight.distance),
            );
            update_render_object_transform(objects, self.line, transform);
        }
        update_render_object_visibility(objects, self.line, line.is_some());
        let target = sight.and_then(|sight| {
            sight.marker_size.map(|size| {
                RenderTransform::from_translation(sight.ray.get_point(sight.distance))
                    .with_scale(Vec3::splat(size))
            })
        });
        if let Some(transform) = target {
            update_render_object_transform(objects, self.marker, transform);
        }
        update_render_object_visibility(objects, self.marker, target.is_some());
    }

    fn remove(self, objects: &mut RenderObjects) {
        remove_render_object(objects, self.line);
        remove_render_object(objects, self.marker);
    }
}

#[derive(Resource, Default)]
struct CreatureVisualRegistry {
    objects: HashMap<Entity, CreatureVisual>,
}

fn sync_creature_visuals(
    mut registry: ResMut<CreatureVisualRegistry>,
    mut render_objects: ResMut<RenderObjects>,
    creatures: Query<(Entity, &LocalCreatureDebugVisual)>,
) {
    let mut observed = HashSet::new();
    for (entity, marker) in &creatures {
        if !marker.enabled {
            continue;
        }
        observed.insert(entity);
        let visual = *registry
            .objects
            .entry(entity)
            .or_insert_with(|| CreatureVisual {
                sight: SightObjects::issue(
                    &mut render_objects,
                    "Creature Debug Gaze",
                    RenderMaterial::unlit([0.2, 1.0, 0.25, 1.0]),
                ),
                focus: SightObjects::issue(
                    &mut render_objects,
                    "Player Debug Focus",
                    RenderMaterial::unlit([1.0, 0.55, 0.05, 1.0]),
                ),
            });
        visual.sight.sync(&mut render_objects, marker.sight);
        // The first-person camera and Creature gaze can share the same ray.
        let distinct_focus = marker
            .focus
            .filter(|focus| marker.sight.is_none_or(|sight| sight.ray != focus.ray));
        visual.focus.sync(&mut render_objects, distinct_focus);
    }

    // Remove objects in the same update when disabled or when their source is gone.
    let removed = registry
        .objects
        .keys()
        .filter(|entity| !observed.contains(entity))
        .copied()
        .collect::<Vec<_>>();
    for entity in removed {
        if let Some(visual) = registry.objects.remove(&entity) {
            visual.sight.remove(&mut render_objects);
            visual.focus.remove(&mut render_objects);
        }
    }
}
