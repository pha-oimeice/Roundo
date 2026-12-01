use bevy::{prelude::*, scene::Scene};
use roundo_controller::ControllableIntentBodies;
use roundo_creature::IntentBodyId;

use super::{GameMenu, body_panel_scene, body_row_scene};
use crate::launcher::{
    launcher_ui::LauncherFont,
    local_game::{LocalControl, LocalPlayer},
};

#[derive(Clone, Component, Default)]
pub(super) struct AvatarRows;

#[derive(Clone, Component, Default)]
pub(super) struct AvatarPage;

#[derive(Default)]
pub(super) struct AvatarRowsCache {
    container: Option<Entity>,
    entries: Vec<(IntentBodyId, Entity, String)>,
}

pub(super) fn page_scene(font: Handle<Font>, player_name: String) -> impl Scene {
    let panel = body_panel_scene(
        font,
        player_name,
        bsn_list! {
            AvatarRows
            Node { flex_direction: FlexDirection::Column, row_gap: px(6), flex_shrink: 0.0 }
        },
    );
    bsn! {
        @{panel}
        AvatarPage
    }
}

pub(super) fn sync_intent_bodies(
    control: Res<LocalControl>,
    player: Res<LocalPlayer>,
    access: ControllableIntentBodies,
    menu: Single<&GameMenu>,
    avatar: Single<Entity, With<AvatarPage>>,
    rows: Single<Entity, With<AvatarRows>>,
    bodies: Query<(&IntentBodyId, Option<&Name>)>,
    font: Res<LauncherFont>,
    mut cache: Local<AvatarRowsCache>,
    mut commands: Commands,
) {
    if *control != LocalControl::GameMenu
        || !menu.open_page.is_some_and(|open| open.page == *avatar)
    {
        return;
    }

    let mut entries: Vec<_> = access
        .for_player(player.id)
        .map(|body| {
            let (&id, name) = bodies.get(body).expect("authorized intent body");
            let label = match name {
                Some(name) => name.as_str().to_owned(),
                None => format!("Intent Body #{}", id.0),
            };
            (id, body, label)
        })
        .collect();
    entries.sort_unstable_by_key(|(id, body, _)| (*id, *body));
    if cache.container == Some(*rows) && cache.entries == entries {
        return;
    }

    commands.entity(*rows).despawn_related::<Children>();
    for (_, _, label) in &entries {
        commands
            .spawn_scene(body_row_scene(font.0.clone(), label.clone()))
            .insert(ChildOf(*rows));
    }
    cache.container = Some(*rows);
    cache.entries = entries;
}
