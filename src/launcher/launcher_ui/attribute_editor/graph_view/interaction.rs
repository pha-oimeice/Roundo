//! Picking and painting share the graph projection, including bends and arrowheads.
//! Capture belongs to the viewport, not to a mark that can be culled mid-gesture.
use super::super::{Action, Edge, Endpoints, Notice};
use super::{
    AttributeLibrary, ClientConfigStore, DevPage, DisplayCache, Drawing, Frame, LauncherMenu, Mode,
    Name, View, Viewport,
};
use crate::launcher::local_input::{DoubleClick, Function};
use bevy::{
    picking::{
        hover::HoverMap,
        pointer::{PointerAction, PointerButton, PointerId, PointerInput},
    },
    prelude::*,
    ui::{ComputedUiRenderTargetInfo, UiGlobalTransform, UiScale},
    window::PrimaryWindow,
};
use roundo_contracts::GAME_DOUBLE_CLICK_INTERVAL;
use std::{collections::BTreeMap, sync::Arc, time::Duration};

/// Editor-only, in unscaled layout cells. Source slots belong to the profile instead.
#[derive(Default, Resource)]
pub(in super::super) struct Placements(pub(super) BTreeMap<Name, Vec2>);

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Preview {
    Move(Name, Vec2),
    Wire(Name, Vec2),
    Pair(PendingEdge),
}

#[derive(Clone, Copy)]
pub(in super::super) struct Click {
    button: PointerButton,
    since: Duration,
}

struct FirstClick {
    button: PointerButton,
    node: Option<Name>,
    previous_end: Option<Name>,
    pair: DoubleClick,
}

#[derive(Clone, Copy)]
struct Press {
    name: Name,
    grab: Vec2,
    since: Duration,
}

impl Press {
    fn held(self, now: Duration) -> bool {
        now.saturating_sub(self.since) >= GAME_DOUBLE_CLICK_INTERVAL
    }

    fn center(self, cursor: Vec2, frame: Frame, drawing: &Drawing) -> Vec2 {
        let mut point = cursor + frame.scroll - self.grab * frame.cell();
        if drawing.topology.sources.contains(self.name) {
            point.y = frame.project(drawing.layout.positions[self.name]).y;
        }
        point
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Node(Name),
    Edge(Edge),
    Filtered,
    Blank,
}

enum Gesture {
    Node(Press),
    Surface {
        hit: Hit,
        since: Duration,
        select: bool,
        pan: bool,
        origin: Vec2,
    },
    Pan,
}

#[derive(Default, Resource)]
pub(in super::super) struct PointerState {
    cursor: Option<Vec2>,
    capture: Option<(PointerButton, Gesture)>,
    first: Option<FirstClick>,
    pub(in super::super) pending: Option<PendingEdge>,
    /// Directed endpoints and the pop-up anchor in layout coordinates.
    pub(in super::super) edge: Option<(Edge, Vec2)>,
}

#[derive(Clone, Copy, PartialEq)]
pub(in super::super) struct PendingEdge(pub(super) Name, pub(super) Name);

impl PendingEdge {
    pub(in super::super) fn predecessor(self, target: Name) -> Option<Name> {
        let Self(a, b) = self;
        if target == a {
            Some(b)
        } else if target == b {
            Some(a)
        } else {
            None
        }
    }
}

impl PointerState {
    /// Give immediate single-click feedback, but undo just the provisional end
    /// when a second click on the same target promotes the pair to a start.
    pub(in super::super) fn select(
        &mut self,
        endpoints: &mut Endpoints,
        node: Option<Name>,
        click: Option<Click>,
    ) {
        self.pending = None;
        self.edge = None;
        let previous = self.first.take();
        if let Some(click) = click {
            let mut first = previous
                .filter(|p| p.button == click.button && p.node == node)
                .unwrap_or_else(|| FirstClick {
                    button: click.button,
                    node,
                    previous_end: endpoints.end,
                    pair: default(),
                });
            if first.pair.press(click.since) {
                endpoints.end = first.previous_end;
                endpoints.start = node;
                return;
            }
            first.previous_end = endpoints.end;
            self.first = Some(first);
        }
        endpoints.end = node;
    }

    pub(super) fn decorate(&self, frame: &mut Frame, drawing: &Drawing, mode: Mode, now: Duration) {
        frame.selected_edge = self.edge.map(|(edge, _)| edge);
        frame.preview = self.pending.map(Preview::Pair);
        let Some(cursor) = self.cursor else { return };
        if let Some((_, Gesture::Node(press))) = self.capture
            && press.held(now)
        {
            frame.preview = Some(match mode {
                Mode::View => Preview::Move(press.name, press.center(cursor, *frame, drawing)),
                Mode::Edit => Preview::Wire(press.name, cursor + frame.scroll),
            });
        }
        match frame.hit(drawing, cursor) {
            Hit::Node(name) => frame.hovered = Some(name),
            Hit::Edge(edge) => frame.hovered_edge = Some(edge),
            _ => {}
        }
    }

    fn release(
        &mut self,
        button: PointerButton,
        point: Option<Vec2>,
        now: Duration,
        mode: Mode,
        frame: Frame,
        drawing: &Drawing,
        library: &mut ResMut<AttributeLibrary>,
        placements: &mut ResMut<Placements>,
        notice: &mut Text,
        commands: &mut Commands,
    ) {
        let Some((_, gesture)) = self.capture.take_if(|(held, _)| *held == button) else {
            return;
        };
        let Some(point) = point else {
            self.first = None;
            return;
        };
        let hit = frame.hit(drawing, point);
        let select = |node, since| Action::Select(node, Some(Click { button, since }));
        match gesture {
            Gesture::Surface {
                hit: pressed,
                since,
                select: true,
                ..
            } if hit == pressed => match hit {
                Hit::Blank => commands.trigger(select(None, since)),
                Hit::Edge(edge) => {
                    self.pending = None;
                    self.first = None;
                    self.edge = Some((edge, (point + frame.scroll - frame.offset) / frame.cell()));
                }
                _ => self.first = None,
            },
            Gesture::Node(press) if !press.held(now) && hit == Hit::Node(press.name) => {
                commands.trigger(select(Some(press.name), press.since));
            }
            Gesture::Node(press) if press.held(now) => {
                self.first = None;
                self.edge = None;
                let name = press.name;
                match mode {
                    Mode::Edit => {
                        let node = &drawing.topology.nodes[name];
                        self.pending = match hit {
                            Hit::Node(target)
                                if target != name
                                    && !node.predecessors.contains(target)
                                    && !node.successors.contains(target) =>
                            {
                                Some(PendingEdge(name, target))
                            }
                            _ => None,
                        };
                    }
                    Mode::View => {
                        let center = press.center(point, frame, drawing);
                        let position = (center - frame.offset) / frame.cell();
                        if drawing.topology.sources.contains(name) {
                            let first = drawing.layout.positions[drawing.sources[0].as_str()][0];
                            let slot = ((position.x - first).round() as usize)
                                .min(drawing.sources.len() - 1);
                            if drawing.sources[slot] != name {
                                notice.0 = library
                                    .graph
                                    .move_source(name, slot)
                                    .err()
                                    .unwrap_or_default();
                            }
                        } else {
                            placements.0.insert(name, position);
                        }
                    }
                }
            }
            _ => self.first = None,
        }
    }
}

impl Frame {
    fn hit_tolerance(self) -> f32 {
        // Keep a usable hit area at low zoom, independent of the hover stroke width.
        (self
            .radius()
            .max(f32::from(self.config.node_diameter) * 0.5)
            * 0.25)
            .max(1.)
    }

    fn hit(self, drawing: &Drawing, cursor: Vec2) -> Hit {
        let point = cursor + self.scroll;
        if let Some((name, _)) = drawing
            .layout
            .positions
            .keys()
            .copied()
            .map(|name| (name, point.distance_squared(self.center(drawing, name))))
            .filter(|(_, d)| *d <= self.radius().powi(2))
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            return Hit::Node(name);
        }
        // At crossings prefer the closest eligible edge; a filtered stroke
        // is not a blank-canvas click.
        let mut best = self.hit_tolerance().powi(2);
        let mut hit = Hit::Blank;
        for (&edge, route) in &drawing.layout.routes {
            let enabled = self.interactive(drawing, edge);
            self.edge_segments(drawing, edge, route, |a, b| {
                let distance = point.distance_squared(Segment2d::new(a, b).closest_point(point));
                if distance <= best {
                    if enabled {
                        best = distance;
                        hit = Hit::Edge(edge);
                    } else if hit == Hit::Blank {
                        hit = Hit::Filtered;
                    }
                }
            });
        }
        hit
    }
}

pub(in super::super) fn route_pointer(
    menu: Res<LauncherMenu>,
    view: Res<View>,
    config: Res<ClientConfigStore>,
    cache: Res<DisplayCache>,
    mut pointer: ResMut<PointerState>,
    mut placements: ResMut<Placements>,
    mut library: ResMut<AttributeLibrary>,
    time: Res<Time<Real>>,
    mut inputs: MessageReader<PointerInput>,
    hover: Res<HoverMap>,
    window: Single<&Window, With<PrimaryWindow>>,
    scale: Res<UiScale>,
    viewport: Single<
        (
            Entity,
            &ComputedNode,
            &UiGlobalTransform,
            &ComputedUiRenderTargetInfo,
            &InheritedVisibility,
            &mut ScrollPosition,
        ),
        With<Viewport>,
    >,
    mut notice: Single<&mut Text, With<Notice>>,
    mut commands: Commands,
) {
    let (entity, node, transform, target, visible, mut scroll) = viewport.into_inner();
    let ready = *menu == LauncherMenu::Dev(DevPage::Attributes) && visible.get() && window.focused;
    let (true, Some(drawing), Some(frame), Some(cursor)) =
        (ready, &cache.drawing, cache.frame, window.cursor_position())
    else {
        inputs.clear();
        *pointer = default();
        return;
    };
    if !Arc::ptr_eq(&drawing.topology, &library.graph.analysis) {
        inputs.clear();
        *pointer = default();
        return;
    }
    let over = hover
        .0
        .get(&PointerId::Mouse)
        .is_some_and(|hits| hits.contains_key(&entity));
    let local = |position: Vec2| {
        let point = position * target.scale_factor() / scale.0;
        let normalized = node.normalize_point(*transform, point)? + 0.5;
        (over && normalized.cmpge(Vec2::ZERO).all() && normalized.cmple(Vec2::ONE).all())
            .then_some(normalized * frame.viewport)
    };
    pointer.cursor = local(cursor);
    for input in inputs.read().filter(|i| i.pointer_id == PointerId::Mouse) {
        match input.action {
            PointerAction::Press(button) if pointer.capture.is_none() => {
                let Some(point) = local(input.location.position) else {
                    pointer.first = None;
                    continue;
                };
                let bound =
                    |function: Function| function.matches_pointer_button(config.settings(), button);
                let select = bound(Function::AttributeGraphSelect);
                let pan = bound(Function::AttributeGraphPan);
                if !select && !pan {
                    continue;
                }
                let since = time.elapsed();
                let gesture = match frame.hit(drawing, point) {
                    Hit::Node(name) if select => {
                        let center = frame.project(drawing.layout.positions[name]);
                        Gesture::Node(Press {
                            name,
                            grab: (point + frame.scroll - center) / frame.cell(),
                            since,
                        })
                    }
                    hit => Gesture::Surface {
                        hit,
                        since,
                        select,
                        pan,
                        origin: input.location.position,
                    },
                };
                pointer.capture = Some((button, gesture));
            }
            PointerAction::Move { delta } if delta.is_finite() && delta != Vec2::ZERO => {
                let Some((_, gesture)) = &mut pointer.capture else {
                    continue;
                };
                let movement = match *gesture {
                    Gesture::Surface { origin, pan, .. } => {
                        let movement = (input.location.position - origin) / scale.0;
                        if movement.length() <= frame.hit_tolerance() {
                            continue;
                        }
                        if !pan {
                            pointer.capture = None;
                            pointer.first = None;
                            continue;
                        }
                        *gesture = Gesture::Pan;
                        movement
                    }
                    Gesture::Pan => delta / scale.0,
                    Gesture::Node(_) => continue,
                };
                let range = (node.content_size() - node.size()).max(Vec2::ZERO)
                    * node.inverse_scale_factor();
                scroll.0 = (scroll.0 - movement).clamp(Vec2::ZERO, range);
            }
            PointerAction::Release(button) => pointer.release(
                button,
                local(input.location.position),
                time.elapsed(),
                view.mode,
                frame,
                drawing,
                &mut library,
                &mut placements,
                &mut notice,
                &mut commands,
            ),
            PointerAction::Cancel => *pointer = default(),
            _ => {}
        }
    }
}
