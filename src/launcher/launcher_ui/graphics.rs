use bevy::{
    camera::visibility::VisibilitySystems,
    feathers::controls::{FeathersNumberInput, NumberInputValue, SoftLimit},
    input::{keyboard::KeyboardInput, mouse::MouseScrollPixelsPerLine},
    input_focus::{FocusLost, FocusedInput, InputFocus, InputFocusSystems},
    picking::events::{PointerCancel, PointerScroll},
    prelude::*,
    scene::Scene,
    text::EditableText,
    ui_widgets::ValueChange,
};
use roundo_infrastructure::user_config::{MAX_CHUNK_VIEW_DISTANCE, MIN_CHUNK_VIEW_DISTANCE};

use super::{ClientConfigStore, highlight::Highlight, launcher_label_with_font};

pub(super) const RENDER_RADIUS_LABEL: &str = "Render radius (block)";

pub(super) struct GraphicsPlugin;

impl Plugin for GraphicsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            reset_aborted_radius_edit
                .after(VisibilitySystems::VisibilityPropagate)
                .before(InputFocusSystems::FocusChangeEvents),
        );
    }
}

#[derive(Clone, Component, Default)]
struct RenderRadius {
    scroll_remainder: f32,
}

#[derive(Clone, Component, Default)]
struct RenderRadiusStatus;

pub(super) fn voxel_settings_scene(font: Handle<Font>, radius: i32) -> impl Scene {
    let drag_range = MIN_CHUNK_VIEW_DISTANCE as i32..=MAX_CHUNK_VIEW_DISTANCE as i32;
    bsn! {
        Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, flex_basis: px(0), min_width: px(0), row_gap: px(8) }
        Children [
            Node {
                align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween,
                column_gap: px(12), padding: {UiRect::vertical(px(4))},
            }
            Highlight { idle: Color::NONE }
            Pickable::default()
            Children [
                @launcher_label_with_font(font.clone(), RENDER_RADIUS_LABEL, 16.0)
                TextLayout::no_wrap()
                Node { flex_shrink: 0.0 }
                Pickable::IGNORE
                --
                @FeathersNumberInput
                Node { flex_grow: 0.0, width: px(260), min_width: px(72) }
                AccessibleLabel(RENDER_RADIUS_LABEL)
                RenderRadius
                NumberInputValue::I32(radius)
                SoftLimit::i32(drag_range)
                on(change_render_radius)
                on(scroll_render_radius)
                on(check_radius_on_enter)
                on(check_radius_on_blur)
            ]
            --
            @launcher_label_with_font(font, "", 13.0)
            RenderRadiusStatus
        ]
    }
}

fn change_render_radius(
    event: On<ValueChange<i32>>,
    mut commands: Commands,
    mut config: ResMut<ClientConfigStore>,
    field: Single<(&NumberInputValue, &InheritedVisibility), With<RenderRadius>>,
    mut status: Single<&mut Text, With<RenderRadiusStatus>>,
) {
    let (current, visible) = *field;
    if !visible.get() {
        return;
    }
    if event.is_final {
        commit_render_radius(
            event.source,
            event.value,
            &mut config,
            &mut status,
            &mut commands,
        );
    } else {
        let preview = NumberInputValue::I32(event.value);
        if *current != preview {
            commands.entity(event.source).insert(preview);
        }
    }
}

fn commit_render_radius(
    field: Entity,
    value: i32,
    config: &mut ClientConfigStore,
    status: &mut Text,
    commands: &mut Commands,
) {
    status.0 = config
        .edit_chunk_view_distance(value as f32)
        .err()
        .unwrap_or_default();
    // Refresh even when unchanged, to replace draft text or a failed edit.
    commands.entity(field).insert(NumberInputValue::I32(
        config.settings().world.chunk_view_distance as i32,
    ));
}

fn scroll_render_radius(
    mut event: On<PointerScroll>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut config: ResMut<ClientConfigStore>,
    field: Single<(&InheritedVisibility, &mut RenderRadius)>,
    mut status: Single<&mut Text, With<RenderRadiusStatus>>,
    mut commands: Commands,
) {
    let (visible, mut field) = field.into_inner();
    let lines = event.to_lines(&pixels_per_line).y;
    if !visible.get() || !lines.is_finite() || lines == 0.0 {
        return;
    }
    event.propagate(false);
    let total = field.scroll_remainder + lines;
    field.scroll_remainder = total.fract();
    let step = total.trunc();
    let current = config.settings().world.chunk_view_distance;
    let value = (current + step).clamp(MIN_CHUNK_VIEW_DISTANCE, MAX_CHUNK_VIEW_DISTANCE);
    if value != current {
        commit_render_radius(
            event.entity,
            value as i32,
            &mut config,
            &mut status,
            &mut commands,
        );
    }
}

fn check_radius_on_enter(
    event: On<FocusedInput<KeyboardInput>>,
    inputs: Query<&EditableText>,
    config: Res<ClientConfigStore>,
    mut status: Single<&mut Text, With<RenderRadiusStatus>>,
    mut commands: Commands,
) {
    if event.input.key_code == KeyCode::Enter && event.input.state.is_pressed() {
        reject_invalid_number(
            event.event_target(),
            event.focused_entity,
            &inputs,
            &config,
            &mut status,
            &mut commands,
        );
    }
}

fn check_radius_on_blur(
    event: On<FocusLost>,
    visible: Single<&InheritedVisibility, With<RenderRadius>>,
    inputs: Query<&EditableText>,
    config: Res<ClientConfigStore>,
    mut status: Single<&mut Text, With<RenderRadiusStatus>>,
    mut commands: Commands,
) {
    if !visible.get() {
        return;
    }
    reject_invalid_number(
        event.event_target(),
        event.original_event_target(),
        &inputs,
        &config,
        &mut status,
        &mut commands,
    );
}

fn reject_invalid_number(
    field: Entity,
    editor: Entity,
    inputs: &Query<&EditableText>,
    config: &ClientConfigStore,
    status: &mut Text,
    commands: &mut Commands,
) {
    // Feathers emits no ValueChange for empty or unparseable text.
    if inputs
        .get(editor)
        .is_ok_and(|text| text.value().to_string().trim().parse::<i32>().is_err())
    {
        status.0 = "Enter a whole number for the render radius".into();
        commands.entity(field).insert(NumberInputValue::I32(
            config.settings().world.chunk_view_distance as i32,
        ));
    }
}

fn reset_aborted_radius_edit(
    mut cancellations: MessageReader<PointerCancel>,
    field: Option<Single<(Entity, Ref<InheritedVisibility>, &mut RenderRadius)>>,
    mut status: Single<&mut Text, With<RenderRadiusStatus>>,
    parents: Query<&ChildOf>,
    config: Res<ClientConfigStore>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let Some(field) = field else {
        cancellations.clear();
        return;
    };
    let (field, visible, mut interaction) = field.into_inner();
    let inside_field =
        |entity| entity == field || parents.iter_ancestors(entity).any(|parent| parent == field);
    // Feathers consumes PointerCancel on a child, so read the picking message.
    let cancelled = cancellations.read().any(|event| inside_field(event.entity));
    let hidden = visible.is_changed() && !visible.get();
    if hidden || cancelled {
        commands.entity(field).insert(NumberInputValue::I32(
            config.settings().world.chunk_view_distance as i32,
        ));
    }
    if hidden {
        status.0.clear();
        *interaction = RenderRadius::default();
        if focus.get().is_some_and(inside_field) {
            focus.clear();
        }
    }
}
