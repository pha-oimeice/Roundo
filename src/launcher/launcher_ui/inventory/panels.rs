use bevy::{
    ecs::system::SystemParam,
    feathers::{controls::FeathersButton, display::caption, font_styles::InheritableFont},
    prelude::*,
    text::LineBreak,
    ui_widgets::Activate,
};

use super::{
    GridView, PlacedItem, SELECTION_COLOR,
    items::{ItemSelection, ItemTile},
};
use crate::launcher::{
    launcher_ui::{DIVIDER, SIDEBAR, show_node},
    local_game::enter_item_space,
};

#[derive(Clone, Copy, Component)]
enum ItemPane {
    Inspect,
    Modify,
}

#[derive(Component)]
struct ItemPaneText(ItemPane);

#[derive(Component)]
struct SelectionPreview;

#[derive(Component)]
struct InventoryNotice;

pub(super) fn spawn(commands: &mut Commands, root: Entity, viewport: Entity, font: &Handle<Font>) {
    for (kind, title, width) in [
        (ItemPane::Inspect, "Item Information", percent(20)),
        (ItemPane::Modify, "Modify Item", percent(100)),
    ] {
        let pane = commands
            .spawn((
                ChildOf(root),
                kind,
                Visibility::Hidden,
                Node {
                    display: Display::None,
                    position_type: PositionType::Absolute,
                    right: if matches!(kind, ItemPane::Inspect) {
                        percent(100)
                    } else {
                        px(0)
                    },
                    top: px(0),
                    width,
                    height: percent(100),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(12)),
                    row_gap: px(8),
                    overflow: Overflow::clip(),
                    border: UiRect::all(px(1)),
                    ..Default::default()
                },
                BackgroundColor(SIDEBAR),
                BorderColor::all(DIVIDER),
                Pickable::default(),
            ))
            .id();
        commands.spawn((ChildOf(pane), label(font, title, 18.0)));
        commands.spawn((ChildOf(pane), ItemPaneText(kind), label(font, "", 15.0)));
        if matches!(kind, ItemPane::Modify) {
            commands.spawn_scene(bsn! {
                @FeathersButton { @caption: bsn! { @caption("Back") } }
                ChildOf(pane)
                InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                Node { align_self: AlignSelf::Start }
                on(close_modify)
            });
            commands.spawn_scene(bsn! {
                @FeathersButton { @caption: bsn! { @caption("Enter Space") } }
                ChildOf(pane)
                InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                Node { align_self: AlignSelf::Start }
                on(visit_item_space)
            });
        }
    }
    commands.spawn((
        ChildOf(viewport),
        SelectionPreview,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            border: UiRect::all(px(1)),
            ..Default::default()
        },
        BackgroundColor(SELECTION_COLOR.with_alpha(0.15)),
        BorderColor::all(SELECTION_COLOR),
        ZIndex(i32::MAX - 1),
        Pickable::IGNORE,
    ));
    commands.spawn((
        ChildOf(viewport),
        InventoryNotice,
        label(font, "", 14.0),
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            bottom: px(0),
            left: px(0),
            max_width: percent(100),
            padding: UiRect::axes(px(8), px(4)),
            ..Default::default()
        },
        BackgroundColor(SIDEBAR),
        ZIndex(i32::MAX),
    ));
}

fn label(font: &Handle<Font>, text: &str, size: f32) -> (Text, TextFont, TextLayout, Pickable) {
    (
        Text::new(text),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(size),
            ..Default::default()
        },
        TextLayout {
            linebreak: LineBreak::AnyCharacter,
            ..Default::default()
        },
        Pickable::IGNORE,
    )
}

fn close_modify(_: On<Activate>, mut view: Single<&mut GridView>) {
    view.modify = None;
    view.notice = None;
}

fn visit_item_space(_: On<Activate>, view: Single<(Entity, &GridView)>, mut commands: Commands) {
    let (viewport, view) = *view;
    let Some(selected) = &view.modify else { return };
    let (id, instance) = (selected.id, selected.instance.clone());
    commands.queue(move |world: &mut World| {
        if !world
            .get::<GridView>(viewport)
            .and_then(|view| view.modify.as_ref())
            .is_some_and(|selected| selected.id == id && selected.instance == instance)
        {
            return;
        }
        let result = enter_item_space(world, id, &instance);
        if let Some(mut view) = world.get_mut::<GridView>(viewport) {
            view.notice = result.err();
        }
    });
}

#[derive(SystemParam)]
pub(super) struct Panels<'w, 's> {
    panes: Query<
        'w,
        's,
        (
            &'static ItemPane,
            &'static mut Node,
            &'static mut Visibility,
        ),
        Without<ItemTile>,
    >,
    details: Query<'w, 's, (&'static ItemPaneText, &'static mut Text), Without<InventoryNotice>>,
    preview: Single<
        'w,
        's,
        &'static mut Node,
        (
            With<SelectionPreview>,
            Without<ItemPane>,
            Without<ItemTile>,
            Without<InventoryNotice>,
        ),
    >,
    notice: Single<
        'w,
        's,
        (&'static mut Node, &'static mut Text),
        (With<InventoryNotice>, Without<ItemPane>, Without<ItemTile>),
    >,
}

impl Panels<'_, '_> {
    pub(super) fn render(&mut self, view: &GridView, entries: Result<&[PlacedItem], &str>) {
        let resolve = |selection: &ItemSelection| {
            entries
                .ok()
                .and_then(|items| items.iter().find(|item| selection.matches(item)))
        };
        let inspected = view.inspect.as_ref().and_then(resolve);
        let modified = view.modify.as_ref().and_then(resolve);
        for (kind, mut node, mut visibility) in &mut self.panes {
            let show = match kind {
                ItemPane::Inspect => view.modify.is_none() && inspected.is_some(),
                ItemPane::Modify => view.modify.is_some(),
            };
            if show != (node.display != Display::None) {
                show_node(&mut node, &mut visibility, show);
            }
        }
        for (kind, mut text) in &mut self.details {
            match kind.0 {
                ItemPane::Inspect => {
                    if let Some(item) = inspected {
                        text.set_if_neq(Text::new(item_details(item)));
                    }
                }
                ItemPane::Modify if view.modify.is_some() => {
                    let details = match modified {
                        Some(item) => {
                            let details = item_details(item);
                            if let Some(notice) = &view.notice {
                                format!("{details}\n\n{notice}")
                            } else {
                                details
                            }
                        }
                        None => entries
                            .err()
                            .unwrap_or("This item is no longer in the inventory.")
                            .to_owned(),
                    };
                    text.set_if_neq(Text::new(details));
                }
                _ => {}
            }
        }
        let node = &mut *self.preview;
        let selection = view
            .gesture
            .as_ref()
            .and_then(|gesture| gesture.selection_box());
        if let Some(area) = selection {
            let origin = view.origin_offset();
            let min = origin + area.min;
            let end = origin + area.end;
            let scale = 100.0 / view.visible_span;
            node.set_if_neq(Node {
                position_type: PositionType::Absolute,
                left: percent((min.x * scale) as f32),
                top: percent((min.y * scale) as f32),
                width: percent(((end.x - min.x) * scale) as f32),
                height: percent(((end.y - min.y) * scale) as f32),
                border: UiRect::all(px(1)),
                ..Default::default()
            });
        } else if node.display != Display::None {
            node.display = Display::None;
        }
        let (node, text) = &mut *self.notice;
        let notice = view.notice.as_deref().unwrap_or_default();
        let display = if notice.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
        text.set_if_neq(Text::new(notice));
    }
}

fn item_details(item: &PlacedItem) -> String {
    let placement = item.placement;
    format!(
        "Item ID\n{}\n\nSize\n{} × {}\n\nGrid Position\n({}, {})",
        item.id.as_u128(),
        placement.size.x,
        placement.size.y,
        placement.position.x,
        placement.position.y
    )
}
