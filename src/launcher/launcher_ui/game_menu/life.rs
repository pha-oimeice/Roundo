use bevy::{prelude::*, scene::Scene};
use roundo_life::{LifeHandle, LifeInstances};

use super::{GameMenu, body_panel_scene, body_row_scene};
use crate::launcher::{launcher_ui::LauncherFont, local_game::LocalControl};

pub(super) const TITLE: &str = "Life";

#[derive(Clone, Component, Default)]
pub(super) struct LifePage;

#[derive(Clone, Component, Default)]
pub(super) struct LifeRows(Option<Vec<(LifeHandle, String)>>);

pub(super) fn page_scene(font: Handle<Font>) -> impl Scene {
    bsn! {
        @body_panel_scene(font, TITLE, bsn_list! {
            LifeRows
            Node { flex_direction: FlexDirection::Column, row_gap: px(6), flex_shrink: 0.0 }
        })
        LifePage
    }
}

pub(super) fn sync_lives(
    control: Res<LocalControl>,
    instances: LifeInstances,
    menu: Single<&GameMenu>,
    page: Single<Entity, With<LifePage>>,
    rows: Single<(Entity, &mut LifeRows)>,
    names: Query<&Name>,
    font: Res<LauncherFont>,
    mut commands: Commands,
) {
    if *control != LocalControl::GameMenu || !menu.open_page.is_some_and(|open| open.page == *page)
    {
        return;
    }

    let mut entries: Vec<_> = instances
        .lives()
        .map(|handle| {
            let entity = instances.resolve_life(handle).expect("live Life instance");
            let label = match names.get(entity) {
                Ok(name) => name.as_str().to_owned(),
                Err(_) => format!("{TITLE} (entity {entity})"),
            };
            (handle, label)
        })
        .collect();
    entries.sort_unstable_by_key(|(handle, _)| *handle);

    let (list, mut rows) = rows.into_inner();
    if rows.0.as_ref() == Some(&entries) {
        return;
    }
    commands.entity(list).despawn_related::<Children>();
    if entries.is_empty() {
        commands
            .spawn_scene(body_row_scene(font.0.clone(), "No Life instances.".into()))
            .insert(ChildOf(list));
    } else {
        for (_, label) in &entries {
            commands
                .spawn_scene(body_row_scene(font.0.clone(), label.clone()))
                .insert(ChildOf(list));
        }
    }
    rows.0 = Some(entries);
}
