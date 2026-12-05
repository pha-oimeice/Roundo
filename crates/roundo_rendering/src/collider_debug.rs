use avian3d::{
    parry::shape::SharedShape,
    prelude::{Collider, ColliderOf, Position, RigidBody, Rotation},
};
use bevy::{
    camera::visibility::VisibilitySystems,
    gizmos::{GizmoAsset, retained::Gizmo},
    light::NotShadowCaster,
    prelude::*,
    transform::TransformSystems,
};
use std::{collections::HashMap, sync::Arc};

mod geometry;
use geometry::ColliderGeometry;

/// Toggles the collision geometry overlay without changing physics or scene visibility.
#[derive(Resource)]
pub struct ColliderDebug {
    pub enabled: bool,
    /// Uniform visual scale around each collider's bounds center. Must be finite and at least 1.
    pub visual_scale: f32,
    /// Fill transparency in 0..=1; outlines remain opaque.
    pub fill_transparency: f32,
}

impl Default for ColliderDebug {
    fn default() -> Self {
        Self {
            enabled: false,
            visual_scale: 1.001,
            fill_transparency: 0.8,
        }
    }
}

pub(crate) struct ColliderDebugPlugin;

impl Plugin for ColliderDebugPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ColliderDebug>().add_systems(
            PostUpdate,
            sync_collider_debug
                .after(TransformSystems::Propagate)
                .before(VisibilitySystems::CalculateBounds)
                .before(VisibilitySystems::VisibilityPropagate),
        );
    }
}

#[derive(Component)]
struct ColliderDebugVisual;

struct VisualEntry {
    shape: SharedShape,
    body: RigidBody,
    visual: Option<VisualInstance>,
}

struct VisualInstance {
    entity: Entity,
    center: Vec3,
}

#[derive(Default)]
struct ColliderDebugCache {
    entries: HashMap<Entity, VisualEntry>,
    materials: Option<ColliderMaterials>,
}

struct ColliderMaterials {
    stationary: Handle<StandardMaterial>,
    kinematic: Handle<StandardMaterial>,
    dynamic: Handle<StandardMaterial>,
    opacity: f32,
}

impl ColliderMaterials {
    fn new(materials: &mut Assets<StandardMaterial>, opacity: f32) -> Self {
        let mut fill = |body| {
            materials.add(StandardMaterial {
                base_color: body_color(body).with_alpha(opacity),
                alpha_mode: AlphaMode::Blend,
                unlit: true,
                cull_mode: None,
                // Collider faces can lie on the opaque terrain surface.
                depth_bias: 1.0,
                ..Default::default()
            })
        };
        Self {
            stationary: fill(RigidBody::Static),
            kinematic: fill(RigidBody::Kinematic),
            dynamic: fill(RigidBody::Dynamic),
            opacity,
        }
    }

    fn sync_opacity(&mut self, materials: &mut Assets<StandardMaterial>, opacity: f32) {
        if self.opacity == opacity {
            return;
        }
        for handle in [&self.stationary, &self.kinematic, &self.dynamic] {
            materials
                .get_mut(handle)
                .expect("cached collider debug material")
                .base_color
                .set_alpha(opacity);
        }
        self.opacity = opacity;
    }

    fn for_body(&self, body: RigidBody) -> Handle<StandardMaterial> {
        match body {
            RigidBody::Static => self.stationary.clone(),
            RigidBody::Kinematic => self.kinematic.clone(),
            RigidBody::Dynamic => self.dynamic.clone(),
        }
    }
}

fn body_color(body: RigidBody) -> Color {
    match body {
        RigidBody::Static => Color::srgb(0.0, 1.0, 0.0),
        RigidBody::Kinematic => Color::srgb(1.0, 1.0, 0.0),
        RigidBody::Dynamic => Color::srgb(1.0, 0.0, 0.0),
    }
}

fn visual_transform(translation: Vec3, rotation: Quat, center: Vec3, scale: f32) -> Transform {
    Transform {
        // Keep the collider's center fixed even if its local origin is at its feet or a corner.
        translation: translation + rotation * (center * (1.0 - scale)),
        rotation,
        scale: Vec3::splat(scale),
    }
}

fn sync_collider_debug(
    mut commands: Commands,
    debug: Res<ColliderDebug>,
    colliders: Query<
        (
            Entity,
            &Collider,
            &Position,
            &Rotation,
            Option<&GlobalTransform>,
            Option<&ColliderOf>,
        ),
        Without<ColliderDebugVisual>,
    >,
    bodies: Query<&RigidBody>,
    mut visuals: Query<(&mut Transform, &mut GlobalTransform), With<ColliderDebugVisual>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut gizmos: ResMut<Assets<GizmoAsset>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut cache: Local<ColliderDebugCache>,
) {
    if !debug.enabled {
        for (_, entry) in cache.entries.drain() {
            if let Some(visual) = entry.visual {
                commands.entity(visual.entity).try_despawn();
            }
        }
        return;
    }
    let scale = debug.visual_scale;
    assert!(
        scale.is_finite() && scale >= 1.0,
        "collider debug visual scale must be finite and at least 1"
    );
    assert!(
        (0.0..=1.0).contains(&debug.fill_transparency),
        "collider debug fill transparency must be in 0..=1"
    );
    let opacity = 1.0 - debug.fill_transparency;

    let ColliderDebugCache {
        entries,
        materials: palette,
    } = &mut *cache;
    let palette = palette.get_or_insert_with(|| ColliderMaterials::new(&mut materials, opacity));
    palette.sync_opacity(&mut materials, opacity);
    entries.retain(|&entity, entry| {
        let live = colliders.contains(entity);
        if !live && let Some(visual) = &entry.visual {
            commands.entity(visual.entity).try_despawn();
        }
        live
    });

    for (entity, collider, position, rotation, global, owner) in &colliders {
        let body = bodies
            .get(owner.map_or(entity, |owner| owner.body))
            .copied()
            // Avian also permits standalone colliders, which have no moving body.
            .unwrap_or(RigidBody::Static);
        // Follow the visual pose when present, as Avian's debug gizmos do, and support
        // colliders authored only with a physics pose. The shape already includes scale.
        let (translation, rotation) = global.map_or_else(
            || (position.0, Quat::from(*rotation)),
            |global| (global.translation(), global.rotation()),
        );
        let shape = collider.shape_scaled();

        if let Some(entry) = entries.get(&entity) {
            if entry.body == body && Arc::ptr_eq(&entry.shape.0, &shape.0) {
                let Some(visual) = &entry.visual else {
                    continue;
                };
                if let Ok((mut local, mut world)) = visuals.get_mut(visual.entity) {
                    let transform = visual_transform(translation, rotation, visual.center, scale);
                    local.set_if_neq(transform);
                    world.set_if_neq(GlobalTransform::from(transform));
                    continue;
                }
            }
            if let Some(visual) = &entry.visual {
                commands.entity(visual.entity).try_despawn();
            }
        }

        let visual = match ColliderGeometry::build(shape, body_color(body)) {
            Ok((mesh, outline)) => {
                let center = shape.compute_local_aabb().center();
                let transform = visual_transform(translation, rotation, center, scale);
                let mut visual = commands.spawn((
                    ColliderDebugVisual,
                    transform,
                    // The propagation systems already ran for this frame.
                    GlobalTransform::from(transform),
                    Gizmo {
                        handle: gizmos.add(outline),
                        // Keep the fully opaque outline readable against opaque scene geometry.
                        depth_bias: -1.0,
                        ..Default::default()
                    },
                ));
                if let Some(mesh) = mesh {
                    visual.insert((
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(palette.for_body(body)),
                        NotShadowCaster,
                    ));
                }
                Some(VisualInstance {
                    entity: visual.id(),
                    center,
                })
            }
            Err(error) => {
                error!("Cannot draw debug geometry for collider {entity:?}: {error}");
                None
            }
        };
        entries.insert(
            entity,
            VisualEntry {
                shape: shape.clone(),
                body,
                visual,
            },
        );
    }
}
