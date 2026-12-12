use super::{DIVIDER, SIDEBAR, launcher_label_with_font, launcher_scroll_area_scene, show_node};
use bevy::{
    ecs::template::{EntityTemplate, FromTemplate},
    feathers::{
        controls::{ButtonVariant, FeathersButton},
        display::caption,
        font_styles::InheritableFont,
    },
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    scene::Scene,
    ui_widgets::Activate,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Component, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum DirectoryKind {
    Local,
    Remote,
    Profile,
    Structures,
}

#[derive(Resource, Default)]
pub(super) struct DirectoryFeedback(BTreeMap<DirectoryKind, String>);

impl DirectoryFeedback {
    pub(super) fn clear(&mut self, kind: DirectoryKind) {
        self.0.remove(&kind);
    }

    pub(super) fn report(&mut self, kind: DirectoryKind, error: String) {
        warn!("{error}");
        self.0.insert(kind, error);
    }
}

pub(super) fn sync_directory_feedback(
    feedback: Res<DirectoryFeedback>,
    mut labels: Query<(&DirectoryKind, &mut Text, &mut Node)>,
) {
    if !feedback.is_changed() {
        return;
    }
    for (kind, mut text, mut node) in &mut labels {
        if let Some(error) = feedback.0.get(kind) {
            text.0.clone_from(error);
            node.display = Display::Flex;
        } else {
            text.0.clear();
            node.display = Display::None;
        }
    }
}

pub(super) fn directory_scene(
    kind: DirectoryKind,
    font: Handle<Font>,
    rows: impl Scene,
    add_button: impl Scene,
    form_slot: impl Scene,
    search: impl Scene,
) -> impl Scene {
    let scroll = launcher_scroll_area_scene(bsn_list! {
        @{rows}
        Node { flex_direction: FlexDirection::Column, row_gap: px(8), flex_shrink: 0.0 }
        --
        Node { align_items: AlignItems::Center, column_gap: px(12), flex_shrink: 0.0 }
        Children [
            Node { flex_grow: 1.0, height: px(1) }
            BackgroundColor(DIVIDER)
            --
            @{add_button}
            Node { width: px(88), height: px(36) }
            InheritableFont { font: {font.clone()}, font_size: FontSize::Px(24.0) }
        ]
        --
        @{form_slot}
        Node { flex_direction: FlexDirection::Column, flex_shrink: 0.0 }
    });
    bsn! {
        Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, min_height: px(0), row_gap: px(12) }
        Children [
            @{scroll}
            Node { padding: {UiRect::right(px(12))} }
            --
            @launcher_label_with_font(font, "", 13.0)
            kind
            Node { display: Display::None }
            --
            @{search}
        ]
    }
}

pub(super) fn directory_row_scene() -> impl Scene {
    bsn! { Node { flex_direction: FlexDirection::Column, flex_shrink: 0.0 } }
}

pub(super) fn directory_row_title_scene(row: EntityTemplate, body: EntityTemplate) -> impl Scene {
    bsn! {
        @FeathersButton
        Node {
            flex_grow: 1.0, min_width: px(0), min_height: px(36),
            justify_content: JustifyContent::SpaceBetween, column_gap: px(12), overflow: {Overflow::clip()},
        }
        DirectoryDisclosure { row, body }
        on(toggle_directory_details)
    }
}

pub(super) fn directory_row_action_scene() -> impl Scene {
    bsn! {
        @FeathersButton { @variant: ButtonVariant::Primary }
        Node { min_width: px(76), min_height: px(36) }
    }
}

pub(super) fn directory_detail_button_scene(
    font: Handle<Font>,
    title: &'static str,
    variant: ButtonVariant,
) -> impl Scene {
    bsn! {
        @FeathersButton { @caption: bsn! { @caption(title) }, @variant: variant }
        InheritableFont { font: font, font_size: FontSize::Px(16.0) }
        Node { align_self: AlignSelf::FlexEnd }
    }
}

pub(super) fn directory_row_details_scene() -> impl Scene {
    bsn! {
        Visibility::Hidden
        Node { display: Display::None, flex_direction: FlexDirection::Column, row_gap: px(8), padding: {UiRect::all(px(12))} }
        BackgroundColor(SIDEBAR)
    }
}

pub(super) fn sync_directory_row_visibility(
    row: Entity,
    node: &mut Node,
    visibility: &mut Visibility,
    matches: bool,
    filter: Entity,
    parents: &Query<&ChildOf>,
    focus: &mut InputFocus,
) {
    if matches == (node.display != Display::None) {
        return;
    }
    show_node(node, visibility, matches);
    if !matches
        && let Some(focused) = focus.get()
        && parents
            .iter_ancestors(focused)
            .any(|ancestor| ancestor == row)
    {
        focus.set(filter, FocusCause::Auto);
    }
}

#[derive(Component, FromTemplate)]
pub(super) struct DirectoryDisclosure {
    pub row: Entity,
    pub body: Entity,
}

#[derive(Component, FromTemplate)]
pub(super) struct DirectoryIndicator(pub Entity);

pub(super) fn toggle_directory_details(
    event: On<Activate>,
    disclosures: Query<(Entity, &DirectoryDisclosure, Option<&DirectoryIndicator>)>,
    parents: Query<&ChildOf>,
    mut bodies: Query<(&mut Node, &mut Visibility)>,
    mut indicators: Query<&mut Text>,
) {
    let (_, selected, _) = disclosures.get(event.entity).expect("directory disclosure");
    let list = parents.get(selected.row).expect("directory row parent").0;
    for (button, disclosure, indicator) in &disclosures {
        if parents.get(disclosure.row).expect("directory row parent").0 != list {
            continue;
        }
        let (mut body, mut visibility) =
            bodies.get_mut(disclosure.body).expect("directory details");
        let is_open = body.display != Display::None;
        let should_open = button == event.entity && !is_open;
        if should_open == is_open {
            continue;
        }
        let (display, details_visibility, symbol) = if should_open {
            (Display::Flex, Visibility::Inherited, "−")
        } else {
            (Display::None, Visibility::Hidden, "+")
        };
        body.display = display;
        *visibility = details_visibility;
        if let Some(indicator) = indicator {
            indicators
                .get_mut(indicator.0)
                .expect("directory indicator")
                .0 = symbol.into();
        }
    }
}
