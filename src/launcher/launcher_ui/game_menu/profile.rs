use bevy::{
    feathers::{theme::ThemeTextColor, tokens},
    prelude::*,
    scene::Scene,
};
use roundo_controller::ControllableIntentBodies;
use roundo_creature::IntentBodyId;

use super::{GameMenu, page_root_scene};
use crate::launcher::{
    launcher_ui::{
        BACKGROUND, LauncherFont, SIDEBAR, content_header_divider_scene, launcher_label_with_font,
        launcher_scroll_area_scene,
    },
    local_game::{LocalControl, LocalPlayer},
};

#[derive(Clone, Component, Default)]
pub(super) struct ProfileRows;

#[derive(Clone, Component, Default)]
pub(super) struct ProfilePage;

#[derive(Default)]
pub(super) struct ProfileRowsCache {
    container: Option<Entity>,
    entries: Vec<(IntentBodyId, Entity, String)>,
}

pub(super) fn page_scene(font: Handle<Font>) -> impl Scene {
    bsn! {
        @page_root_scene()
        ProfilePage
        Node {
            width: percent(30), flex_shrink: 0.0,
            flex_direction: FlexDirection::Column, row_gap: px(12),
            margin: {UiRect::all(px(12))}, padding: {UiRect::all(px(16))},
            border_radius: {BorderRadius::all(px(8))}, overflow: {Overflow::clip()},
        }
        BackgroundColor(BACKGROUND)
        Children [
            @launcher_label_with_font(font, "Controllable Intent Bodies", 20.0)
            --
            @content_header_divider_scene()
            --
            @launcher_scroll_area_scene(bsn_list! {
                ProfileRows
                Node { flex_direction: FlexDirection::Column, row_gap: px(6), flex_shrink: 0.0 }
            })
        ]
    }
}

pub(super) fn sync_intent_bodies(
    control: Res<LocalControl>,
    player: Res<LocalPlayer>,
    access: ControllableIntentBodies,
    menu: Single<&GameMenu>,
    profile: Single<Entity, With<ProfilePage>>,
    rows: Single<Entity, With<ProfileRows>>,
    bodies: Query<(&IntentBodyId, Option<&Name>)>,
    font: Res<LauncherFont>,
    mut cache: Local<ProfileRowsCache>,
    mut commands: Commands,
) {
    if *control != LocalControl::GameMenu
        || !menu.open_page.is_some_and(|open| open.page == *profile)
    {
        return;
    }

    let mut entries: Vec<_> = access
        .for_player(player.0)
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
    if entries.is_empty() {
        let font = font.0.clone();
        commands
            .spawn_scene(bsn! {
                @launcher_label_with_font(font, "No controllable intent bodies.", 16.0)
                ThemeTextColor(tokens::TEXT_DIM)
                Pickable::IGNORE
            })
            .insert(ChildOf(*rows));
    } else {
        for (_, _, label) in &entries {
            commands
                .spawn_scene(intent_body_row_scene(font.0.clone(), label.clone()))
                .insert(ChildOf(*rows));
        }
    }
    cache.container = Some(*rows);
    cache.entries = entries;
}

fn intent_body_row_scene(font: Handle<Font>, label: String) -> impl Scene {
    bsn! {
        Node {
            align_items: AlignItems::Center, min_height: px(36), flex_shrink: 0.0,
            padding: {UiRect::axes(px(10), px(6))}, border_radius: {BorderRadius::all(px(4))},
        }
        BackgroundColor(SIDEBAR)
        Children [ @launcher_label_with_font(font, label, 16.0) ]
    }
}
