//! Projects opted-in local Creature bodies into debug render objects.
use crate::{
    RenderMaterial, RenderMesh, RenderObject, RenderObjectId, RenderObjectSync, RenderObjects,
    RenderTransform, issue_render_object, remove_render_object, update_render_object_transform,
    update_render_object_visibility,
};
use bevy::prelude::{
    App, Component, Entity, IntoScheduleConfigs, Plugin, PostUpdate, Quat, Query, Ray3d, ResMut,
    Resource, Transform, Vec3,
};
use bevy::transform::TransformSystems;
use roundo_creature::AabbDimensions;
use std::collections::{HashMap, HashSet};

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct LocalCreatureDebugVisual {
    pub show_body: bool,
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
    body: RenderObjectId,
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
    creatures: Query<(
        Entity,
        &LocalCreatureDebugVisual,
        &Transform,
        &AabbDimensions,
    )>,
) {
    let mut observed = HashSet::new();
    for (entity, marker, transform, aabb) in &creatures {
        observed.insert(entity);
        // Movement size and world-axis alignment come from the same geometry
        // as the solver; neither gaze nor the locomotion frame rotates the box.
        let center = aabb.center_at(transform.translation);
        let body_transform = RenderTransform::from_parts(center, Quat::IDENTITY, aabb.size());
        let visual = *registry.objects.entry(entity).or_insert_with(|| {
            let body_material = RenderMaterial::unlit([1.0, 0.55, 0.05, 1.0]);
            CreatureVisual {
                body: issue_render_object(
                    &mut render_objects,
                    RenderObject::new(
                        RenderMesh::cuboid(Vec3::ONE),
                        body_material.clone(),
                        body_transform,
                    )
                    .with_name("Creature Debug Body")
                    .with_visibility(marker.show_body),
                ),
                sight: SightObjects::issue(
                    &mut render_objects,
                    "Creature Debug Gaze",
                    RenderMaterial::unlit([0.2, 1.0, 0.25, 1.0]),
                ),
                focus: SightObjects::issue(
                    &mut render_objects,
                    "Player Debug Focus",
                    body_material,
                ),
            }
        });
        update_render_object_transform(&mut render_objects, visual.body, body_transform);
        update_render_object_visibility(&mut render_objects, visual.body, marker.show_body);
        visual.sight.sync(&mut render_objects, marker.sight);
        visual.focus.sync(&mut render_objects, marker.focus);
    }

    // Render objects outliving their source entity are removed in the same update.
    let removed = registry
        .objects
        .keys()
        .filter(|entity| !observed.contains(entity))
        .copied()
        .collect::<Vec<_>>();
    for entity in removed {
        if let Some(visual) = registry.objects.remove(&entity) {
            remove_render_object(&mut render_objects, visual.body);
            visual.sight.remove(&mut render_objects);
            visual.focus.remove(&mut render_objects);
        }
    }
}
