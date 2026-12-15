//! Editor-owned draft and its disposable projection into the game's voxel renderer.

use bevy::{
    gizmos::{GizmoAsset, retained::Gizmo},
    prelude::*,
    ui::IsDefaultUiCamera,
    window::{CursorOptions, PrimaryWindow},
};
use roundo_local_coordinate::{
    AtomicVoxelId, AtomicVoxelRegistry, EMPTY_VOXEL_ID, LocalCoordinate, LocalCoordinateId,
    LocalCoordinateIdentity, PositionedAtomicVoxel,
};
use roundo_marionette::ClientPlayerController;
use roundo_rendering::DebugCamera;

use super::{
    local_game::{LocalControl, LocalScreen, attach_detached_camera, set_cursor},
    structure_library::{StructureDraft, StructureLibrary},
};

pub(super) struct StructureScenePlugin;

impl Plugin for StructureScenePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(LocalScreen::Editor), install_scene)
            .add_systems(OnExit(LocalScreen::Editor), retire_scene);
    }
}

#[derive(Resource)]
pub(super) struct StructureSession {
    library: StructureLibrary,
    pub(super) draft: StructureDraft,
    pub(super) origin: [i64; 3],
    pub(super) notice: String,
    pub(super) brush: AtomicVoxelId,
    preview: Option<Entity>,
}

impl StructureSession {
    pub(super) fn prepare(
        library: StructureLibrary,
        draft: StructureDraft,
        registry: &AtomicVoxelRegistry,
    ) -> Result<Self, String> {
        // A rendered voxel's half-cell center has to be exactly representable as f32.
        let edge = draft.bounds.as_ref()[0];
        let limit = 1_i64 << (f32::MANTISSA_DIGITS - 1);
        if edge > limit {
            return Err(format!(
                "This {edge}-voxel edge exceeds the renderer's unit-grid range ({limit})."
            ));
        }
        let brush = draft
            .palette
            .values()
            .next()
            .map(|(_, voxel)| *voxel)
            .unwrap_or_else(|| registry.default_placed_voxel());
        Ok(Self {
            library,
            draft,
            brush,
            origin: [0; 3],
            notice: String::new(),
            preview: None,
        })
    }

    pub(super) fn cycle_brush(&mut self, registry: &AtomicVoxelRegistry) {
        let mut entries = registry.entries();
        self.brush = entries
            .find(|(id, _)| *id > self.brush)
            .or_else(|| registry.entries().next())
            .expect("registry has a placement voxel")
            .0;
    }

    pub(super) fn toggle_dependency(
        &mut self,
        registry: &AtomicVoxelRegistry,
    ) -> Result<(), String> {
        if self.draft.local_id(self.brush).is_some() {
            self.draft.remove_dependency(self.brush)
        } else {
            self.draft.declare(self.brush, registry)
        }
    }

    pub(super) fn save(&mut self) -> Result<(), String> {
        self.library.save(&mut self.draft)
    }

    pub(super) fn toggle(
        &mut self,
        position: [i64; 3],
        coordinates: &mut Query<&mut LocalCoordinate>,
    ) -> Result<(), String> {
        self.draft
            .bounds
            .validate(&position)
            .map_err(|error| error.to_string())?;
        let entity = self.preview.ok_or("Structure preview is not installed")?;
        let mut preview = coordinates
            .get_mut(entity)
            .map_err(|error| error.to_string())?;
        let voxel_position = grid_position(position);
        let old = self
            .draft
            .occupied
            .get(&position)
            .map(|key| self.draft.palette[key].1);
        if preview.voxel(voxel_position) != old {
            return Err("Structure draft and its preview no longer agree".into());
        }
        let next = if old.is_some() {
            None
        } else {
            Some(
                self.draft
                    .local_id(self.brush)
                    .ok_or("Declare the voxel before placing it.")?,
            )
        };
        let voxel = next.map_or(EMPTY_VOXEL_ID, |key| self.draft.palette[&key].1);
        if !preview.apply_voxel(PositionedAtomicVoxel {
            position: voxel_position,
            voxel,
        }) {
            return Err("The voxel preview did not accept the edit".into());
        }
        if let Some(key) = next {
            self.draft.occupied.insert(position, key);
        } else {
            self.draft.occupied.remove(&position);
        }
        self.draft.dirty = true;
        Ok(())
    }
}

fn grid_position(position: [i64; 3]) -> IVec3 {
    IVec3::from_array(
        position.map(|axis| i32::try_from(axis).expect("validated renderable coordinate")),
    )
}

fn install_scene(
    mut commands: Commands,
    mut session: ResMut<StructureSession>,
    mut controller: ResMut<ClientPlayerController>,
    mut control: ResMut<LocalControl>,
    mut gizmos: ResMut<Assets<GizmoAsset>>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut debug: Single<&mut Camera, With<DebugCamera>>,
) {
    let preview =
        LocalCoordinate::from_voxels(session.draft.occupied.iter().map(|(&position, key)| {
            PositionedAtomicVoxel {
                position: grid_position(position),
                voxel: session.draft.palette[key].1,
            }
        }));
    let edge = session.draft.bounds.as_ref()[0] as f32;
    let entity = commands.spawn_empty().id();
    // This key belongs to the temporary preview, not to the structure file or a game save.
    commands.entity(entity).insert((
        LocalCoordinateIdentity(LocalCoordinateId(entity.to_bits())),
        preview,
        Gizmo {
            handle: gizmos.add(outline(edge)),
            ..Default::default()
        },
        DespawnOnExit(LocalScreen::Editor),
    ));
    let center = Vec3::splat(edge * 0.5);
    let camera = commands
        .spawn((
            Camera3d::default(),
            Projection::Perspective(PerspectiveProjection {
                far: PerspectiveProjection::default().far.max(edge * 4.0),
                ..Default::default()
            }),
            Transform::from_translation(center + Vec3::splat(edge)).looking_at(center, Vec3::Y),
            IsDefaultUiCamera,
            DespawnOnExit(LocalScreen::Editor),
        ))
        .id();
    attach_detached_camera(&mut commands, camera);
    session.preview = Some(entity);
    controller.bind_camera(camera);
    debug.is_active = false;
    *control = if window.focused {
        LocalControl::Playing
    } else {
        LocalControl::PauseMenu
    };
}

fn outline(edge: f32) -> GizmoAsset {
    let mut gizmo = GizmoAsset::new();
    for axis in 0..3 {
        for x in [0.0, edge] {
            for y in [0.0, edge] {
                let mut start = Vec3::ZERO;
                start[(axis + 1) % 3] = x;
                start[(axis + 2) % 3] = y;
                let mut end = start;
                end[axis] = edge;
                gizmo.line(start, end, Color::WHITE);
            }
        }
    }
    gizmo
}

fn retire_scene(
    mut commands: Commands,
    mut controller: ResMut<ClientPlayerController>,
    mut control: ResMut<LocalControl>,
    mut debug: Single<&mut Camera, With<DebugCamera>>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
) {
    *controller = ClientPlayerController::default();
    *control = LocalControl::Loading;
    set_cursor(&mut cursor, false);
    debug.is_active = true;
    commands.remove_resource::<StructureSession>();
}
