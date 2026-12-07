use bevy::{
    ecs::template::FromTemplate,
    feathers::controls::FeathersButton,
    input_focus::tab_navigation::TabGroup,
    picking::hover::Hovered,
    prelude::*,
    scene::{Scene, SceneList},
    text::FontSourceTemplate,
    ui::OverrideClip,
};

use super::super::local_game::LocalScreen;
use super::{
    BACKGROUND, DIVIDER, SIDEBAR, content_header_divider_scene, launcher_label_with_font,
    primary_pointer_target_scene,
};

pub(super) const WIDTH_PX: f32 = 80.0;
pub(super) const GAP_PX: f32 = 12.0;

pub(super) struct MenuRailPlugin;

impl Plugin for MenuRailPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            update_button_hover.run_if(in_state(LocalScreen::Game)),
        );
    }
}

#[derive(Clone, Copy)]
pub(super) enum RailSide {
    Left,
    Right,
}

#[derive(Component, FromTemplate)]
struct RailButtonLabel(Entity);

pub(super) fn overlay_scene(side: RailSide) -> impl Scene {
    let justify_content = match side {
        RailSide::Left => JustifyContent::FlexStart,
        RailSide::Right => JustifyContent::FlexEnd,
    };
    bsn! {
        GlobalZIndex(2)
        TabGroup
        Visibility::Hidden
        Pickable::IGNORE
        Node {
            display: Display::None, position_type: PositionType::Absolute,
            top: px(0), left: px(0), width: percent(100), height: percent(100),
            justify_content,
        }
    }
}

pub(super) fn rail_scene(side: RailSide) -> impl Scene {
    let border = match side {
        RailSide::Left => UiRect::right(px(1)),
        RailSide::Right => UiRect::left(px(1)),
    };
    bsn! {
        Node {
            width: px(WIDTH_PX), flex_shrink: 0.0,
            flex_direction: FlexDirection::Column, row_gap: px(GAP_PX),
            align_items: AlignItems::Center, padding: {UiRect::vertical(px(GAP_PX))},
            border,
        }
        BackgroundColor(SIDEBAR)
        BorderColor::all(DIVIDER)
    }
}

pub(super) fn page_panel_scene(
    font: Handle<Font>,
    title: impl Into<String>,
    contents: impl SceneList,
) -> impl Scene {
    bsn! {
        Visibility::Hidden
        Node {
            display: Display::None, min_width: px(0), min_height: px(0),
            width: percent(30), flex_shrink: 0.0,
            flex_direction: FlexDirection::Column, row_gap: px(GAP_PX),
            margin: {UiRect::all(px(GAP_PX))}, padding: {UiRect::all(px(16))},
            border_radius: {BorderRadius::all(px(8))}, overflow: {Overflow::clip()},
        }
        BackgroundColor(BACKGROUND)
        Children [
            @launcher_label_with_font(font, title, 20.0)
            --
            @content_header_divider_scene()
            --
            {contents}
        ]
    }
}

pub(super) fn button_scene(
    side: RailSide,
    font: Handle<Font>,
    label: impl Into<String>,
    icon: impl Scene,
) -> impl Scene {
    let label = label.into();
    let (left, right, margin) = match side {
        RailSide::Left => (percent(100), Val::Auto, UiRect::left(px(16))),
        RailSide::Right => (Val::Auto, percent(100), UiRect::right(px(16))),
    };
    bsn! {
        @FeathersButton
        AccessibleLabel({label.clone()})
        Pickable::IGNORE
        RailButtonLabel(#HoverLabel)
        Node {
            width: px(54), height: px(54), flex_shrink: 0.0,
            padding: UiRect::ZERO,
            border_radius: {BorderRadius::all(percent(50))},
        }
        Children [
            @{icon}
            --
            @primary_pointer_target_scene()
            Node { border_radius: {BorderRadius::all(percent(50))} }
            --
            #HoverLabel
            Text(label)
            TextFont { font: {FontSourceTemplate::Handle(font.into())}, font_size: FontSize::Px(16.0) }
            TextLayout::no_wrap()
            Visibility::Hidden
            Pickable::IGNORE
            OverrideClip
            Node {
                position_type: PositionType::Absolute, left, right, margin,
                padding: {UiRect::axes(px(10), px(5))}, border_radius: {BorderRadius::all(px(6))},
            }
            BackgroundColor(BACKGROUND)
        ]
    }
}

fn update_button_hover(
    mut buttons: Query<(&Hovered, &RailButtonLabel, &mut UiTransform), Changed<Hovered>>,
    mut labels: Query<&mut Visibility>,
) {
    for (hovered, label, mut transform) in &mut buttons {
        let (scale, visibility) = if hovered.0 {
            (1.08, Visibility::Inherited)
        } else {
            (1.0, Visibility::Hidden)
        };
        transform.scale = Vec2::splat(scale);
        *labels.get_mut(label.0).expect("rail button hover label") = visibility;
    }
}
