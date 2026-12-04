use bevy::{
    camera::visibility::VisibilitySystems,
    gizmos::{
        AppGizmoBuilder,
        config::{GizmoConfig, GizmoConfigGroup},
    },
    mesh::skinning::SkinnedMesh,
    prelude::*,
    transform::TransformSystems,
};
use std::collections::HashSet;

/// Enables a debug overlay for skinned meshes under this model root.
#[derive(Component, Default)]
#[require(Visibility)]
pub struct SkeletonDebug {
    pub enabled: bool,
}

pub(crate) struct SkeletonDebugPlugin;

#[derive(Default, Reflect, GizmoConfigGroup)]
struct SkeletonGizmos;

impl Plugin for SkeletonDebugPlugin {
    fn build(&self, app: &mut App) {
        app.insert_gizmo_config(
            SkeletonGizmos,
            GizmoConfig {
                // Gizmos draw at the end of the transparent phase. Move their depth to the
                // near plane so the skinned mesh's existing depth cannot hide its bones.
                depth_bias: -1.0,
                ..Default::default()
            },
        )
        .add_systems(
            PostUpdate,
            draw_skeletons
                .after(TransformSystems::Propagate)
                .after(VisibilitySystems::VisibilityPropagate),
        );
    }
}

fn draw_skeletons(
    mut gizmos: Gizmos<SkeletonGizmos>,
    models: Query<(Entity, &SkeletonDebug, &InheritedVisibility)>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    skins: Query<(&SkinnedMesh, &InheritedVisibility)>,
    positions: Query<&GlobalTransform>,
    mut joints: Local<HashSet<Entity>>,
) {
    for (model, debug, visibility) in &models {
        if !debug.enabled || !visibility.get() {
            continue;
        }
        joints.clear();
        for child in children.iter_descendants(model) {
            if let Ok((skin, visibility)) = skins.get(child)
                && visibility.get()
            {
                // GLB primitives on the same skin share the same live joint entities.
                joints.extend(skin.joints.iter().copied());
            }
        }
        for &joint in joints.iter() {
            let Some(parent) = parents
                .iter_ancestors(joint)
                .take_while(|&ancestor| ancestor != model)
                .find(|ancestor| joints.contains(ancestor))
            else {
                continue;
            };
            if let Ok([start, end]) = positions.get_many([parent, joint]) {
                let (start, end) = (start.translation(), end.translation());
                if start != end {
                    gizmos.line(start, end, Color::default());
                }
            }
        }
    }
}
