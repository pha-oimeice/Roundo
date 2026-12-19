//! Only the clipped portion of a drawing needs UI entities. Lines are interchangeable;
//! node controls retain their entity (and focus) while their attribute stays visible.
use super::super::{Action, activate};
use super::{Drawing, Edge, Frame, Name, Preview};
use crate::launcher::launcher_ui::{BACKGROUND, SIDEBAR};
use bevy::{
    color::palettes::css::{GOLD, LIGHT_GREEN, LIGHT_SKY_BLUE, ORANGE},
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

fn arrow(line: &mut impl FnMut(Vec2, Vec2), tip: Vec2, direction: Vec2, radius: f32) {
    let base = tip - direction * radius * 0.65;
    let wing = direction.perp() * radius * 0.35;
    line(base + wing, tip);
    line(base - wing, tip);
}

impl Frame {
    /// Emit exactly the visible stroke geometry for rendering and picking.
    pub(super) fn edge_segments(
        self,
        drawing: &Drawing,
        (from, to): Edge,
        route: &[[f32; 2]],
        mut line: impl FnMut(Vec2, Vec2),
    ) {
        let radius = self.radius();
        let dragging = matches!(self.preview, Some(Preview::Move(n, _)) if n == from || n == to);
        let bends = if dragging {
            &[][..]
        } else {
            &route[1..route.len() - 1]
        };
        let mut a = self.center(drawing, from);
        let b = self.center(drawing, to);
        if bends.is_empty() && a.distance(b) <= radius * 2. {
            return;
        }
        let first = bends.first().map_or(b, |&point| self.project(point));
        a += (first - a).normalize_or_zero() * radius;
        for &bend in bends {
            let next = self.project(bend);
            line(a, next);
            a = next;
        }
        let direction = (b - a).normalize_or_zero();
        let tip = b - direction * radius;
        line(a, tip);
        arrow(&mut line, tip, direction, radius);
    }
}

impl Preview {
    fn draw(self, line: &mut impl FnMut(Vec2, Vec2, Color, f32), drawing: &Drawing, frame: Frame) {
        let (from, end, directed) = match self {
            Self::Move(..) => return,
            Self::Wire(name, cursor) => (name, cursor, false),
            Self::Pair(edge) => {
                if let Some(target) = frame.hovered
                    && let Some(source) = edge.predecessor(target)
                {
                    (source, frame.center(drawing, target), true)
                } else {
                    (edge.0, frame.center(drawing, edge.1), false)
                }
            }
        };
        let radius = frame.radius();
        let start = frame.center(drawing, from);
        let direction = (end - start).normalize_or_zero();
        let trim = if matches!(self, Self::Pair(..)) {
            radius
        } else {
            0.
        };
        let length = start.distance(end) - radius - trim;
        if length <= 0. {
            return;
        }
        let start = start + direction * radius;
        let width = (frame.zoom * 2.).max(1.);
        let color = Color::from(LIGHT_SKY_BLUE);
        // Keep the dashed connection under the translucent direction preview.
        let dash = (radius * 0.5).max(width);
        let mut distance = 0.;
        while distance < length {
            line(
                start + direction * distance,
                start + direction * (distance + dash).min(length),
                color,
                width,
            );
            distance += dash * 2.;
        }
        if directed {
            let tip = end - direction * radius;
            let ghost = Color::from(LIGHT_GREEN).with_alpha(0.55);
            line(start, tip, ghost, width * 2.);
            arrow(
                &mut |a, b| line(a, b, ghost, width * 2.),
                tip,
                direction,
                radius,
            );
        }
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
        let endpoints = frame.endpoints;
        let active_node = frame.hovered.or(endpoints.start.xor(endpoints.end));
        let selected = active_node.map(|name| &drawing.topology.nodes[name]);
        let radius = frame.radius();
        let diameter = radius * 2.;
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
            let edge = (from, to);
            let (color, active) = if !frame.interactive(drawing, edge) {
                (Color::WHITE.with_alpha(0.25), false)
            } else if frame.hovered_edge == Some(edge) {
                (Color::from(ORANGE), true)
            } else if frame.selected_edge == Some(edge) {
                (Color::from(LIGHT_SKY_BLUE), true)
            } else if active_node == Some(to) {
                (Color::from(GOLD), true)
            } else if active_node == Some(from)
                || (endpoints.start.is_some() && endpoints.end.is_some())
            {
                (Color::from(LIGHT_GREEN), true)
            } else {
                (
                    Color::WHITE.with_alpha(if selected.is_some() { 0.45 } else { 0.68 }),
                    false,
                )
            };
            let mut width = (frame.zoom * if active { 3.0 } else { 2.0 }).max(1.0);
            if frame.hovered_edge == Some(edge) || frame.selected_edge == Some(edge) {
                width += frame.zoom.max(1.);
            }
            frame.edge_segments(drawing, edge, route, |a, b| line(a, b, color, width));
        }
        if let Some(preview) = frame.preview {
            preview.draw(&mut line, drawing, frame);
        }
        for id in self.lines.drain(count..) {
            commands.entity(id).despawn();
        }

        let mut old = std::mem::take(&mut self.nodes);
        for &name in drawing.layout.positions.keys() {
            let center = frame.center(drawing, name);
            let half = frame.cell() * 0.5;
            if !intersects(center - half, center + half, frame) {
                continue;
            }
            let (circle, caption) = old.remove(name).unwrap_or_else(|| {
                let action = Action::Select(Some(name), None);
                let circle = commands
                    .spawn_scene(bsn! {
                        Button TabIndex(0) Pickable::IGNORE
                        AccessibleLabel(name)
                        action
                        on(activate)
                    })
                    .insert(ChildOf(canvas))
                    .id();
                let caption = commands
                    .spawn((
                        ChildOf(canvas),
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
            let moving = matches!(frame.preview, Some(Preview::Move(n, _)) if n == name);
            let source = drawing.topology.sources.contains(name);
            let (color, filled) = if frame.hovered == Some(name) || moving {
                (Color::from(LIGHT_SKY_BLUE), true)
            } else if endpoints.start == Some(name) {
                (Color::from(LIGHT_GREEN), true)
            } else if endpoints.end == Some(name) {
                (Color::from(GOLD), true)
            } else if selected.is_some_and(|n| n.predecessors.contains(name)) {
                (Color::from(GOLD), true)
            } else if selected.is_some_and(|n| n.successors.contains(name)) {
                (Color::from(LIGHT_GREEN), true)
            } else if selected.is_some() {
                (Color::WHITE.with_alpha(0.35), false)
            } else if source {
                (Color::from(LIGHT_SKY_BLUE), false)
            } else {
                (Color::WHITE, false)
            };
            let mut node = rect(center, Vec2::splat(diameter));
            node.border_radius = BorderRadius::all(percent(50));
            node.border = UiRect::all(px(((if source { 3. } else { 2. }) * frame.zoom).max(1.)));
            let endpoint = endpoints.start == Some(name) || endpoints.end == Some(name);
            commands.entity(circle).insert((
                node,
                BorderColor::all(if endpoint { Color::WHITE } else { color }),
                BackgroundColor(if filled { color } else { SIDEBAR }),
                ZIndex(if moving { 3 } else { 1 }),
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
                ZIndex(if moving { 4 } else { 2 }),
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
