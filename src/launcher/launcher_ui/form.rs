use bevy::{
    feathers::{
        controls::{ButtonVariant, FeathersButton, FeathersTextInput, FeathersTextInputContainer},
        display::caption,
        font_styles::InheritableFont,
    },
    input_focus::{AutoFocus, FocusCause, InputFocus},
    prelude::*,
    scene::{Scene, SceneList},
    text::{EditableText, TextEdit},
    ui::InteractionDisabled,
};
use roundo_infrastructure::user_config::{ConfigDirectory, LauncherEntryId, LauncherRecord};

use super::{
    SIDEBAR,
    directory::{DirectoryFeedback, DirectoryKind},
    launcher_label_with_font,
};

pub(super) struct TextField {
    pub(super) label: &'static str,
    pub(super) required: bool,
}

impl TextField {
    pub(super) fn display_label(&self) -> String {
        if self.required {
            format!("{}*", self.label)
        } else {
            self.label.to_owned()
        }
    }

    pub(super) fn read(&self, input: &EditableText) -> Option<String> {
        let value = input.value().to_string();
        let trimmed = value.trim();
        (!self.required || !trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    pub(super) fn create_scene(
        &self,
        font: Handle<Font>,
        title: &'static str,
        input: impl Scene,
        extra_fields: impl SceneList,
        cancel: impl Scene,
        submit: impl Scene,
    ) -> impl Scene {
        let label = self.display_label();
        let required = self.required;
        bsn! {
            Node { flex_direction: FlexDirection::Column, row_gap: px(12), padding: {UiRect::all(px(12))} }
            BackgroundColor(SIDEBAR)
            Children [
                @launcher_label_with_font(font.clone(), title, 18.0)
                --
                Node { align_items: AlignItems::Center, column_gap: px(12) }
                Children [
                    @launcher_label_with_font(font.clone(), label, 16.0)
                    --
                    @FeathersTextInputContainer
                    InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                    Node { min_width: px(0) }
                    Children [
                        @FeathersTextInput
                        @{input}
                        Node { min_width: px(0) }
                        AutoFocus
                    ]
                ]
                --
                {extra_fields}
                --
                Node { justify_content: JustifyContent::FlexEnd, column_gap: px(8) }
                Children [
                    @FeathersButton { @caption: bsn! { @caption("Cancel") } }
                    InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                    @{cancel}
                    --
                    @FeathersButton { @caption: bsn! { @caption("Create") }, @variant: ButtonVariant::Primary }
                    InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                    @{required.then(|| bsn! { InteractionDisabled })}
                    @{submit}
                ]
            ]
        }
    }

    pub(super) fn rename_scene(
        &self,
        font: Handle<Font>,
        name: &str,
        accessible_label: &'static str,
    ) -> impl Scene + use<> {
        let label = self.display_label();
        let initial_name = TextEdit::Insert(name.to_owned().into());
        bsn! {
            Node { align_items: AlignItems::Center, column_gap: px(8) }
            Children [
                @launcher_label_with_font(font.clone(), label, 16.0)
                --
                @FeathersTextInputContainer
                InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                Node { min_width: px(0) }
                Children [
                    @FeathersTextInput
                    AccessibleLabel(accessible_label)
                    Node { min_width: px(0) }
                    EditableText { pending_edits: {vec![initial_name]} }
                ]
            ]
        }
    }

    pub(super) fn commit_rename<T: LauncherRecord>(
        &self,
        input: &mut EditableText,
        id: LauncherEntryId,
        committed_name: &str,
        name_field: impl Fn(&mut T) -> &mut String,
        feedback: &mut DirectoryFeedback,
        kind: DirectoryKind,
    ) -> Option<T> {
        let Some(name) = self.read(input) else {
            replace_input(input, committed_name);
            feedback.report(kind, format!("{} must not be empty", self.label));
            return None;
        };
        if name == committed_name {
            replace_input(input, committed_name);
            return None;
        }
        let result = ConfigDirectory::executable().update_launcher_entry(id, |record: &mut T| {
            let current = name_field(record);
            if *current != committed_name {
                return Err("name changed on disk; reopen the launcher before renaming".into());
            }
            current.clone_from(&name);
            Ok(())
        });
        match result {
            Ok(record) => {
                replace_input(input, &name);
                feedback.clear(kind);
                Some(record)
            }
            Err(error) => {
                replace_input(input, committed_name);
                feedback.report(kind, error);
                None
            }
        }
    }
}

pub(super) fn close_directory_form(
    commands: &mut Commands,
    focus: &mut InputFocus,
    form: Entity,
    add: Entity,
) {
    focus.set(add, FocusCause::Auto);
    commands.entity(form).try_despawn();
}

fn replace_input(input: &mut EditableText, value: &str) {
    if input.value().to_string() != value {
        input.clear();
        input.queue_edit(TextEdit::Insert(value.to_owned().into()));
    }
}
