use std::collections::HashSet;

use bevy::{color::Hsla, ecs::system::SystemParam, math::DVec2, prelude::*};

use super::{BACKGROUND, GridView, MAX_VISIBLE_CELLS, items::ItemTile};
use crate::launcher::launcher_ui::DIVIDER;

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

impl Axis {
    fn node(self, offset: Val, thickness: Val, start: Val, length: Val) -> Node {
        let (left, top, width, height) = match self {
            Self::X => (offset, start, thickness, length),
            Self::Y => (start, offset, length, thickness),
        };
        Node {
            position_type: PositionType::Absolute,
            left,
            top,
            width,
            height,
            ..Default::default()
        }
    }
}

#[derive(Component)]
enum GridMark {
    Origin(Axis),
    Line,
}

pub(super) fn spawn_origin(commands: &mut Commands, viewport: Entity) {
    let color = Color::Hsla(Hsla {
        hue: 0.0,
        ..Hsla::from(BACKGROUND)
    });
    for axis in [Axis::X, Axis::Y] {
        commands.spawn((
            ChildOf(viewport),
            GridMark::Origin(axis),
            Node {
                display: Display::None,
                ..Default::default()
            },
            BackgroundColor(color),
            ZIndex(0),
            Pickable::IGNORE,
        ));
    }
}

#[derive(SystemParam)]
pub(super) struct Grid<'w, 's> {
    marks: Query<'w, 's, (Entity, &'static GridMark, &'static mut Node), Without<ItemTile>>,
}

impl Grid<'_, '_> {
    pub(super) fn render(
        &mut self,
        commands: &mut Commands,
        viewport: Entity,
        view: &GridView,
        occupied: &HashSet<IVec2>,
    ) {
        let span = view.visible_span;
        let origin = view.origin_offset();
        let to_percent = |cells: f64| percent((cells / span * 100.0) as f32);
        let mut layouts = Vec::new();
        let mut blocked = Vec::new();
        let first_boundary = -origin.floor();
        let first_line = origin.rem_euclid(DVec2::ONE);
        for axis in [Axis::X, Axis::Y] {
            let normal = axis as usize;
            let tangent = 1 - normal;
            for index in 0..MAX_VISIBLE_CELLS {
                let offset = first_line[normal] + f64::from(index);
                if !(0.0 < offset && offset < span) {
                    continue;
                }
                let boundary = first_boundary[normal] + f64::from(index);
                blocked.clear();
                for &cell in occupied {
                    // Item borders draw the edges of occupied cells.
                    let edge = f64::from(cell[normal]);
                    if boundary != edge && boundary != edge + 1.0 {
                        continue;
                    }
                    let start = origin[tangent] + f64::from(cell[tangent]);
                    let from = start.max(0.0);
                    let to = (start + 1.0).min(span);
                    if from < to {
                        blocked.push((from, to));
                    }
                }
                blocked.sort_unstable_by(|(from, _), (other, _)| from.total_cmp(other));
                let mut cursor = 0.0;
                let mut add_line = |from, to| {
                    layouts.push(axis.node(
                        to_percent(offset),
                        px(1),
                        to_percent(from),
                        to_percent(to - from),
                    ));
                };
                for &(from, to) in &blocked {
                    if cursor < from {
                        add_line(cursor, from);
                    }
                    cursor = cursor.max(to);
                }
                if cursor < span {
                    add_line(cursor, span);
                }
            }
        }

        // Line nodes are interchangeable; reuse them as intervals are split or merged.
        let mut lines = layouts.into_iter();
        for (entity, mark, mut node) in &mut self.marks {
            match *mark {
                GridMark::Origin(axis) => {
                    let offset = origin[axis as usize];
                    let start = offset.clamp(0.0, span);
                    let end = (offset + 1.0).clamp(0.0, span);
                    if start < end {
                        node.set_if_neq(axis.node(
                            to_percent(start),
                            to_percent(end - start),
                            px(0),
                            percent(100),
                        ));
                    } else if node.display != Display::None {
                        node.display = Display::None;
                    }
                }
                GridMark::Line => {
                    if let Some(layout) = lines.next() {
                        node.set_if_neq(layout);
                    } else {
                        commands.entity(entity).despawn();
                    }
                }
            }
        }
        for node in lines {
            commands.spawn((
                ChildOf(viewport),
                GridMark::Line,
                node,
                BackgroundColor(DIVIDER),
                ZIndex(1),
                Pickable::IGNORE,
            ));
        }
    }
}
