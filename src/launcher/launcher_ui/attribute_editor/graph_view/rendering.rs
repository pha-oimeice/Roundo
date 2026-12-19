//! Only the clipped portion of a drawing needs UI entities. Lines are interchangeable;
//! node controls retain their entity (and focus) while their attribute stays visible.
use super::super::{Action, activate};
use super::{Drawing, Frame, Name};
use crate::launcher::launcher_ui::{BACKGROUND, SIDEBAR, primary_pointer_target_scene};
use bevy::{
    color::palettes::css::{GOLD, LIGHT_GREEN, LIGHT_SKY_BLUE},
    input_focus::{InputFocus, tab_navigation::TabIndex},
    prelude::*,
    ui::UiTransform,
    ui_widgets::Button,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Marks {
    nodes: BTreeMap<Name, (Entity, Entity)>,
    lines: Vec<Entity>,
}

fn rect(center: Vec2, size: Vec2) -> Node {
    let start = center - size * 0.5;
    Node {
        position_type: PositionType::Absolute,
        left: px(start.x),
        top: px(start.y),
        width: px(size.x),
        height: px(size.y),
        ..default()
    }
}

fn intersects(a: Vec2, b: Vec2, frame: Frame) -> bool {
    a.min(b).cmple(frame.scroll + frame.viewport).all() && a.max(b).cmpge(frame.scroll).all()
}

impl Marks {
    pub(super) fn update(
        &mut self,
        commands: &mut Commands,
        canvas: Entity,
        font: &Handle<Font>,
        drawing: &Drawing,
        frame: Frame,
        focus: &mut InputFocus,
    ) {
        let selected = frame.selected.map(|name| &drawing.topology.nodes[name]);
        let diameter = f32::from(frame.config.node_diameter) * frame.zoom;
        let radius = diameter * 0.5;
        let labels = frame.zoom * 100. >= f32::from(frame.config.label_threshold_percent);
        let mut count = 0;
        let mut line = |a: Vec2, b: Vec2, color: Color, thickness: f32| {
            let pad = Vec2::splat(thickness);
            if !intersects(a.min(b) - pad, a.max(b) + pad, frame) {
                return;
            }
            let delta = b - a;
            let entity = if let Some(&id) = self.lines.get(count) {
                id
            } else {
                let id = commands.spawn((ChildOf(canvas), Pickable::IGNORE)).id();
                self.lines.push(id);
                id
            };
            count += 1;
            commands.entity(entity).insert((
                rect((a + b) * 0.5, Vec2::new(delta.length(), thickness)),
                UiTransform::from_rotation(Rot2::radians(delta.to_angle())),
                BackgroundColor(color),
            ));
        };
        for (&(from, to), route) in &drawing.layout.routes {
            let (color, active) = if frame.selected == Some(to) {
                (Color::from(GOLD), true)
            } else if frame.selected == Some(from) {
                (Color::from(LIGHT_GREEN), true)
            } else {
                (
                    Color::WHITE.with_alpha(if selected.is_some() { 0.22 } else { 0.68 }),
                    false,
                )
            };
            let width = (frame.zoom * if active { 3.0 } else { 2.0 }).max(1.0);
            for (i, segment) in route.windows(2).enumerate() {
                let mut a = frame.project(segment[0]);
                let mut b = frame.project(segment[1]);
                let direction = (b - a).normalize_or_zero();
                if i == 0 {
                    a += direction * radius;
                }
                if i + 2 == route.len() {
                    b -= direction * radius;
                    let base = b - direction * radius * 0.65;
                    let wing = direction.perp() * radius * 0.35;
                    line(base + wing, b, color, width);
                    line(base - wing, b, color, width);
                }
                line(a, b, color, width);
            }
        }
        for id in self.lines.drain(count..) {
            commands.entity(id).despawn();
        }

        let mut old = std::mem::take(&mut self.nodes);
        for (&name, &position) in &drawing.layout.positions {
            let center = frame.project(position);
            let half = frame.cell() * 0.5;
            if !intersects(center - half, center + half, frame) {
                continue;
            }
            let (circle, caption) = old.remove(name).unwrap_or_else(|| {
                let action = Action::Pick(name);
                let circle = commands
                    .spawn_scene(bsn! {
                        Button TabIndex(0) Pickable::IGNORE
                        AccessibleLabel(name)
                        action
                        on(activate)
                        Children [
                            @primary_pointer_target_scene()
                            Node { border_radius: {BorderRadius::all(percent(50))} }
                        ]
                    })
                    .insert((ChildOf(canvas), ZIndex(1)))
                    .id();
                let caption = commands
                    .spawn((
                        ChildOf(canvas),
                        ZIndex(2),
                        Pickable::IGNORE,
                        Text::new(name),
                        TextLayout {
                            justify: Justify::Center,
                            ..TextLayout::no_wrap()
                        },
                        BackgroundColor(BACKGROUND),
                        UiTransform::from_xy(percent(-50), px(0)),
                    ))
                    .id();
                (circle, caption)
            });
            self.nodes.insert(name, (circle, caption));
            let picked = frame.selected == Some(name);
            let source = drawing.topology.sources.contains(name);
            let color = if picked {
                Color::from(LIGHT_SKY_BLUE)
            } else if selected.is_some_and(|n| n.predecessors.contains(name)) {
                Color::from(GOLD)
            } else if selected.is_some_and(|n| n.successors.contains(name)) {
                Color::from(LIGHT_GREEN)
            } else if selected.is_some() {
                Color::WHITE.with_alpha(0.35)
            } else if source {
                Color::from(LIGHT_SKY_BLUE)
            } else {
                Color::WHITE
            };
            let mut node = rect(center, Vec2::splat(diameter));
            node.border_radius = BorderRadius::all(percent(50));
            node.border = UiRect::all(px(((if source { 3. } else { 2. }) * frame.zoom).max(1.)));
            commands.entity(circle).insert((
                node,
                BorderColor::all(color),
                BackgroundColor(if picked { color } else { SIDEBAR }),
            ));
            // Let text measurement determine the opaque label width so slanted
            // outgoing edges are not hidden behind a whole column of background.
            let mut label = Node {
                position_type: PositionType::Absolute,
                top: px(center.y + radius),
                left: px(center.x),
                max_width: px(frame.cell().x * 0.96),
                overflow: Overflow::clip(),
                ..default()
            };
            if !labels {
                label.display = Display::None;
            }
            commands.entity(caption).insert((
                label,
                TextColor(color),
                TextFont::from_font_size(FontSize::Px((diameter * 0.46).round().max(1.)))
                    .with_font(font.clone()),
            ));
        }
        for (_, (circle, caption)) in old {
            if focus.get() == Some(circle) {
                focus.clear();
            }
            commands.entity(circle).despawn();
            commands.entity(caption).despawn();
        }
    }
}
