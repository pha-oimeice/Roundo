use bevy::{
    ecs::component::Mutable,
    input_focus::InputFocus,
    prelude::*,
    scene::{Scene, SceneList},
    text::EditableText,
};

use super::{DIVIDER, highlight::Highlight, list_button, list_label, panel_heading_scene, search};

pub(super) fn layout_scene(
    font: Handle<Font>,
    heading: &'static str,
    list: impl Scene,
    footer: impl SceneList,
    detail: impl SceneList,
) -> impl Scene {
    bsn! {
        Node { flex_grow: 1.0, min_height: px(0), min_width: px(0), column_gap: px(12) }
        Children [
            @sidebar_scene()
            Children [
                @panel_heading_scene(font, heading)
                --
                @{list}
                --
                {footer}
            ]
            --
            Node {
                flex_grow: 1.0, flex_basis: px(0), min_width: px(0), min_height: px(0),
                flex_direction: FlexDirection::Column, row_gap: px(8),
            }
            Children [ {detail} ]
        ]
    }
}

fn sidebar_scene() -> impl Scene {
    const RIGHT_PADDING_PX: f32 = 10.0;
    const RIGHT_BORDER_PX: f32 = 1.0;
    const MIN_WIDTH_PX: f32 = search::SEARCH_FIELD_WIDTH_PX + RIGHT_PADDING_PX + RIGHT_BORDER_PX;
    bsn! {
        Node {
            width: percent(30), min_width: px(MIN_WIDTH_PX), max_width: px(260), flex_shrink: 0.0,
            flex_direction: FlexDirection::Column, row_gap: px(8),
            padding: {UiRect::right(px(RIGHT_PADDING_PX))}, border: {UiRect::right(px(RIGHT_BORDER_PX))},
        }
        BorderColor::all(DIVIDER)
    }
}

pub(super) fn header_scene(font: Handle<Font>, name: impl Into<String>) -> impl Scene {
    let name = name.into();
    bsn! {
        @list_button(name.clone())
        Node {
            height: px(34), padding: {UiRect::horizontal(px(4))}, justify_content: JustifyContent::SpaceBetween,
            border: {UiRect::bottom(px(1))},
        }
        BorderColor::all(DIVIDER)
        Children [ @list_label(font, name, 16.0) ]
    }
}

pub(super) fn group_scene(
    font: Handle<Font>,
    name: impl Into<String>,
    header: impl Scene,
    indicator: impl Scene,
    entries: impl Scene,
) -> impl Scene {
    bsn! {
        Node { flex_direction: FlexDirection::Column, flex_shrink: 0.0 }
        Children [
            @header_scene(font.clone(), name)
            @{header}
            Children [
                @list_label(font, expansion_symbol(false), 18.0)
                @{indicator}
            ]
            --
            Node { flex_direction: FlexDirection::Column }
            @{entries}
        ]
    }
}

pub(super) fn entry_scene(font: Handle<Font>, name: impl Into<String>) -> impl Scene {
    let name = name.into();
    bsn! {
        @list_button(name.clone())
        Highlight { idle: Color::NONE }
        Node {
            height: px(30), padding: {UiRect::horizontal(px(6))}, justify_content: JustifyContent::FlexStart,
            border_radius: {BorderRadius::all(px(12))}, overflow: {Overflow::clip()},
        }
        Children [ @list_label(font, name, 15.0) ]
    }
}

fn expansion_symbol(collapsed: bool) -> &'static str {
    if collapsed { "+" } else { "−" }
}

pub(super) fn sync_indicator(text: &mut Text, collapsed: bool) {
    let symbol = expansion_symbol(collapsed);
    if text.0 != symbol {
        text.0 = symbol.into();
    }
}

pub(super) fn reset_hidden_page<
    Page: Component,
    State: Resource<Mutability = Mutable> + Default,
>(
    pages: Query<(Entity, &InheritedVisibility), (With<Page>, Changed<InheritedVisibility>)>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    mut state: ResMut<State>,
    mut search_fields: Query<(&mut EditableText, &mut search::SearchQuery)>,
    mut scroll_positions: Query<&mut ScrollPosition>,
    mut focus: ResMut<InputFocus>,
) {
    for (page, visibility) in &pages {
        if visibility.get() {
            continue;
        }
        *state = State::default();
        for child in children.iter_descendants(page) {
            if let Ok((mut input, mut query)) = search_fields.get_mut(child) {
                search::clear_search(&mut input, &mut query);
            }
            if let Ok(mut scroll) = scroll_positions.get_mut(child) {
                scroll.0 = Vec2::ZERO;
            }
        }
        if focus.get().is_some_and(|entity| {
            entity == page || parents.iter_ancestors(entity).any(|parent| parent == page)
        }) {
            focus.clear();
        }
    }
}
