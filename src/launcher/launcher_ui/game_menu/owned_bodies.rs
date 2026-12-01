use bevy::{prelude::*, scene::Scene};
use roundo_creature::{ExecutionBodyId, IntentBodyId, RecordBodyId};

use super::{body_panel_scene, body_row_scene};
use crate::launcher::{
    launcher_ui::LauncherFont,
    local_game::{LocalControl, LocalPlayer, OwnedConceptBodies},
};

#[derive(Clone, Copy)]
pub(super) enum BodyKind {
    Intent,
    Execution,
    Record,
}

impl BodyKind {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Intent => "Intent Body",
            Self::Execution => "Execution Body",
            Self::Record => "Record Body",
        }
    }
}

#[derive(Clone, Component)]
pub(super) struct OwnedBodyRows {
    kind: BodyKind,
    entries: Vec<(u64, Entity, String)>,
}

pub(super) fn page_scene(font: Handle<Font>, kind: BodyKind) -> impl Scene {
    let rows = OwnedBodyRows {
        kind,
        entries: Vec::new(),
    };
    body_panel_scene(
        font,
        kind.title(),
        bsn_list! {
            rows
            Node { flex_direction: FlexDirection::Column, row_gap: px(6), flex_shrink: 0.0 }
        },
    )
}

pub(super) fn sync_owned_bodies(
    control: Res<LocalControl>,
    player: Res<LocalPlayer>,
    owned: OwnedConceptBodies,
    bodies: Query<(
        Option<&IntentBodyId>,
        Option<&ExecutionBodyId>,
        Option<&RecordBodyId>,
        Option<&Name>,
    )>,
    mut lists: Query<(Entity, &mut OwnedBodyRows)>,
    font: Res<LauncherFont>,
    mut commands: Commands,
) {
    if *control != LocalControl::GameMenu {
        return;
    }

    for (list, mut rows) in &mut lists {
        let title = rows.kind.title();
        let mut entries = owned
            .for_player(player.id)
            .filter_map(|entity| {
                let (intent, execution, record, name) = bodies.get(entity).ok()?;
                let id = match rows.kind {
                    BodyKind::Intent => intent?.0,
                    BodyKind::Execution => execution?.0,
                    BodyKind::Record => record?.0,
                };
                let label = match name {
                    Some(name) => format!("{title} #{id}: {}", name.as_str()),
                    None => format!("{title} #{id}"),
                };
                Some((id, entity, label))
            })
            .collect::<Vec<_>>();
        entries.sort_unstable_by_key(|&(id, entity, _)| (id, entity));
        if rows.entries == entries {
            continue;
        }
        commands.entity(list).despawn_related::<Children>();
        for (_, _, label) in &entries {
            commands
                .spawn_scene(body_row_scene(font.0.clone(), label.clone()))
                .insert(ChildOf(list));
        }
        rows.entries = entries;
    }
}
