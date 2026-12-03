use bevy::{
    feathers::{
        controls::{FeathersTextInput, FeathersTextInputContainer},
        font_styles::InheritableFont,
    },
    prelude::*,
    scene::Scene,
    text::{EditableText, TextEditChange},
};

use super::{menu_emoji_scene, menu_icons};

pub(super) const SEARCH_FIELD_WIDTH_PX: f32 = 240.0;
const SEARCH_FIELD_HEIGHT_PX: f32 = 36.0;

#[derive(Clone, Component, Default)]
pub(super) struct SearchQuery(String);

impl SearchQuery {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn matches(&self, text: &str) -> bool {
        self.is_empty() || text.to_lowercase().contains(&self.0)
    }
}

pub(super) fn clear_search(input: &mut EditableText, query: &mut SearchQuery) {
    input.clear();
    query.0.clear();
}

pub(super) fn search_field_scene(
    font: Handle<Font>,
    emoji: Handle<Font>,
    label: &'static str,
    marker: impl Scene,
) -> impl Scene {
    bsn! {
        @FeathersTextInputContainer
        Node {
            width: px(SEARCH_FIELD_WIDTH_PX), height: px(SEARCH_FIELD_HEIGHT_PX),
            flex_grow: 0.0, flex_shrink: 0.0, align_self: AlignSelf::FlexStart,
        }
        InheritableFont { font: font, font_size: FontSize::Px(16.0) }
        Children [
            @menu_emoji_scene(emoji, menu_icons::SEARCH, 16.0)
            --
            @FeathersTextInput
            AccessibleLabel(label)
            Node { min_width: px(0) }
            SearchQuery
            @{marker}
            on(update_search_query)
        ]
    }
}

fn update_search_query(
    event: On<TextEditChange>,
    mut inputs: Query<(&EditableText, &mut SearchQuery)>,
) {
    let (text, mut query) = inputs.get_mut(event.event_target()).expect("search field");
    let normalized = text.value().to_string().to_lowercase();
    if query.0 != normalized {
        query.0 = normalized;
    }
}
