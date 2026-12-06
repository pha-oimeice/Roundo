use bevy::{
    ecs::system::SystemParam,
    feathers::{controls::FeathersButton, display::caption, font_styles::InheritableFont},
    prelude::*,
    text::LineBreak,
    ui_widgets::Activate,
};

use super::{
    GridView, PlacedItem, SELECTION_COLOR,
    items::{ItemSelection, ItemTile, item_bounds},
};
use crate::launcher::launcher_ui::{DIVIDER, SIDEBAR, show_node};

#[derive(Clone, Copy, Component)]
enum ItemPane {
    Inspect,
    Modify,
}

#[derive(Component)]
struct ItemPaneText(ItemPane);

#[derive(Component)]
struct GridPreview;

#[derive(Component)]
struct CreationNotice;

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
        }
    }
    commands.spawn((
        ChildOf(viewport),
        GridPreview,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            border: UiRect::all(px(1)),
            ..Default::default()
        },
        BackgroundColor::default(),
        BorderColor::default(),
        ZIndex(i32::MAX - 1),
        Pickable::IGNORE,
    ));
    commands.spawn((
        ChildOf(viewport),
        CreationNotice,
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
    details: Query<'w, 's, (&'static ItemPaneText, &'static mut Text), Without<CreationNotice>>,
    preview: Single<
        'w,
        's,
        (
            &'static mut Node,
            &'static mut BackgroundColor,
            &'static mut BorderColor,
        ),
        (
            With<GridPreview>,
            Without<ItemPane>,
            Without<ItemTile>,
            Without<CreationNotice>,
        ),
    >,
    notice: Single<
        'w,
        's,
        (&'static mut Node, &'static mut Text),
        (With<CreationNotice>, Without<ItemPane>, Without<ItemTile>),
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
                        Some(item) => item_details(item),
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
        let (node, fill, border) = &mut *self.preview;
        let mut notice = view.notice.clone().unwrap_or_default();
        let preview = view.gesture.as_ref().and_then(|gesture| {
            if let Some(placement) = gesture.creation_box() {
                let color = match entries.and_then(|items| placement.validate_creation(items)) {
                    Ok(()) => {
                        notice = format!("{} × {}", placement.size.x, placement.size.y);
                        Color::srgb_u8(121, 221, 167)
                    }
                    Err(error) => {
                        notice = error.to_owned();
                        Color::srgb_u8(235, 118, 118)
                    }
                };
                let (min, end) = item_bounds(view, placement);
                Some((min, end, color, 0.3))
            } else {
                let area = gesture.selection_box()?;
                let origin = view.origin_offset();
                Some((origin + area.min, origin + area.end, SELECTION_COLOR, 0.15))
            }
        });
        if let Some((min, end, color, opacity)) = preview {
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
            fill.set_if_neq(BackgroundColor(color.with_alpha(opacity)));
            border.set_if_neq(BorderColor::all(color));
        } else if node.display != Display::None {
            node.display = Display::None;
        }
        let (node, text) = &mut *self.notice;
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
