//! Graphical launcher and local game host.

use std::path::PathBuf;

use bevy::{
    DefaultPlugins,
    app::{App, Plugin, Startup, Update},
    asset::AssetPlugin,
    log::{LogPlugin, info},
    prelude::{IVec2, PluginGroup, Window, WindowPlugin, WindowPosition},
    window::WindowMode,
};
use roundo_infrastructure::toolbox::fs::get_exe_root_path;
use roundo_local_coordinate::{AtomicVoxelRegistry, WorldRenderPlugin, WorldRenderSettings};
use roundo_rendering::{AvatarVisualPlugin, RoundoRenderingPlugin};

mod attribute_library;
mod config;
mod config_store;
mod launcher_ui;
mod local_game;
mod local_input;
mod structure_library;
mod structure_scene;

fn bundled_assets_root() -> PathBuf {
    get_exe_root_path().join("assets")
}

/// Loads client configuration and installs the launcher and 3D rendering.
/// The supplied App must not already have a Bevy runner.
pub(super) struct RoundoLauncherPlugin;

impl Plugin for RoundoLauncherPlugin {
    fn build(&self, app: &mut App) {
        let config = config_store::ClientConfigStore::new(config::load_config());
        let settings = config.settings();
        let voxels = AtomicVoxelRegistry::load_base(
            &bundled_assets_root().join("voxels"),
            &get_exe_root_path().join("saves/voxels"),
        )
        .unwrap_or_else(|error| panic!("cannot load voxel definitions: {error}"));
        voxels
            .validate_world()
            .unwrap_or_else(|error| panic!("cannot initialize world voxels: {error}"));
        app.add_plugins((
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: bundled_assets_root()
                        .into_os_string()
                        .into_string()
                        .expect("bundled asset directory must be valid Unicode"),
                    ..Default::default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Roundo".into(),
                        position: WindowPosition::At(IVec2::new(0, 0)),
                        mode: WindowMode::Windowed,
                        ..Default::default()
                    }),
                    ..Default::default()
                })
                .disable::<LogPlugin>(),
            RoundoRenderingPlugin,
            WorldRenderPlugin,
        ))
        .insert_resource(WorldRenderSettings {
            geometry_lod_pixel_error: settings.world.geometry_lod_pixel_error,
            ..Default::default()
        })
        .add_plugins(AvatarVisualPlugin::new(
            settings,
            local_game::LocalScreen::Launcher,
        ))
        .insert_resource(voxels)
        .insert_resource(config)
        .add_systems(Startup, || info!("Roundo launcher started"))
        .add_systems(Update, config_store::sync_runtime_settings)
        .add_plugins((
            local_game::LocalGamePlugin,
            structure_scene::StructureScenePlugin,
            launcher_ui::LauncherUiPlugin,
        ));
    }
}
