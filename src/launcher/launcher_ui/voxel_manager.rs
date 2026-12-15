//! Per-voxel profiles of the loaded registry. Folded rows expose only a name.

use bevy::{
    feathers::{
        controls::{FeathersTextInput, FeathersTextInputContainer},
        font_styles::InheritableFont,
    },
    prelude::*,
    scene::Scene,
    text::EditableText,
    ui_widgets::Activate,
};
use roundo_local_coordinate::{AtomicVoxelId, AtomicVoxelRegistry, VoxelChoice};

use super::{
    LauncherFont, LauncherMenu, LocalScreen,
    dev_panel::DevPage,
    directory::{directory_row_details_scene, directory_row_scene, directory_row_title_scene},
    highlight::Highlight,
    launcher_label_with_font, launcher_scroll_area_scene, list_button, list_label,
};

#[derive(Clone, Component)]
pub(super) struct Details(AtomicVoxelId);

#[derive(Clone, Component)]
struct ProfileList(AtomicVoxelId);

#[derive(Clone, Component)]
struct ProfileInput(AtomicVoxelId);

#[derive(Clone, Component)]
struct Feedback(AtomicVoxelId);

#[derive(Clone)]
enum Action {
    Select(String),
    Create,
    Adjust(VoxelChoice),
}

#[derive(Clone, Component)]
pub(super) struct Choice(AtomicVoxelId, Action);

pub(super) fn scene(font: Handle<Font>, registry: &AtomicVoxelRegistry) -> impl Scene + use<> {
    let rows = registry
        .entries()
        .map(|(id, voxel)| {
            let (_, names) = registry.profiles(id).expect("loaded profiles");
            let profiles = names
                .map(|name| profile_button(font.clone(), id, name.to_owned()))
                .collect::<Vec<_>>();
            row(font.clone(), id, voxel.name.local().to_owned(), profiles)
        })
        .collect::<Vec<_>>();
    launcher_scroll_area_scene(bsn_list! { {rows} })
}

fn row(
    font: Handle<Font>,
    id: AtomicVoxelId,
    title: String,
    profiles: Vec<impl Scene>,
) -> impl Scene {
    let details = Details(id);
    let list = ProfileList(id);
    let input = ProfileInput(id);
    let feedback = Feedback(id);
    bsn! {
        #VoxelRow
        @directory_row_scene()
        Children [
            @directory_row_title_scene(#VoxelRow, #VoxelDetails)
            Children [
                @launcher_label_with_font(font.clone(), title, 18.0)
                TextLayout { linebreak: LineBreak::AnyCharacter }
                Pickable::IGNORE
            ]
            --
            #VoxelDetails
            @directory_row_details_scene()
            Children [
                @launcher_label_with_font(font.clone(), "", 15.0)
                TextLayout { linebreak: LineBreak::AnyCharacter }
                details
                --
                @launcher_label_with_font(font.clone(), "Profiles", 16.0)
                --
                list
                Node { flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(6) }
                Children [ {profiles} ]
                --
                Node { align_items: AlignItems::Center, column_gap: px(6) }
                Children [
                    @FeathersTextInputContainer
                    InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
                    Node { min_width: px(0), flex_grow: 1.0 }
                    Children [
                        @FeathersTextInput
                        input
                        AccessibleLabel("New voxel profile name")
                        Node { min_width: px(0) }
                    ]
                    --
                    @button(font.clone(), id, Action::Create, "New profile")
                ]
                --
                Node { flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(6) }
                Children [
                    @button(font.clone(), id, Action::Adjust(VoxelChoice::Models), "Use models")
                    --
                    @button(font.clone(), id, Action::Adjust(VoxelChoice::DebugGenerator), "PG: debug_voxel")
                ]
                --
                Node { flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(6) }
                Children [
                    @button(font.clone(), id, Action::Adjust(VoxelChoice::InheritCollider), "Inherit collider")
                    --
                    @button(font.clone(), id, Action::Adjust(VoxelChoice::UnitCubeCollider), "Override: unit_cube")
                ]
                --
                @launcher_label_with_font(font, "", 14.0)
                feedback
                Node { display: Display::None }
                TextLayout { linebreak: LineBreak::AnyCharacter }
            ]
        ]
    }
}

fn profile_button(font: Handle<Font>, id: AtomicVoxelId, name: String) -> impl Scene {
    button(font, id, Action::Select(name.clone()), name)
}

fn button(
    font: Handle<Font>,
    id: AtomicVoxelId,
    action: Action,
    title: impl Into<String>,
) -> impl Scene {
    let choice = Choice(id, action);
    let title = title.into();
    bsn! {
        @list_button(title.clone())
        choice
        Node { min_height: px(32), max_width: percent(100), padding: {UiRect::horizontal(px(8))}, overflow: {Overflow::clip()}, border_radius: {BorderRadius::all(px(4))} }
        on(apply)
        Children [ @list_label(font, title, 15.0) ]
    }
}

fn apply(
    event: On<Activate>,
    screen: Res<State<LocalScreen>>,
    menu: Res<LauncherMenu>,
    buttons: Query<(&Choice, &InheritedVisibility)>,
    mut registry: ResMut<AtomicVoxelRegistry>,
    mut feedback: Query<(&Feedback, &mut Text, &mut Node)>,
    mut inputs: Query<(&ProfileInput, &mut EditableText)>,
    lists: Query<(Entity, &ProfileList)>,
    font: Res<LauncherFont>,
    mut commands: Commands,
) {
    let (choice, visible) = buttons.get(event.entity).expect("voxel choice");
    if *screen.get() != LocalScreen::Launcher
        || *menu != LauncherMenu::Dev(DevPage::Voxels)
        || !visible.get()
    {
        return;
    }
    let id = choice.0;
    let result = match &choice.1 {
        Action::Adjust(value) => registry.apply_choice(id, *value),
        Action::Select(name) => registry.select_profile(id, name),
        Action::Create => {
            let (_, mut input) = inputs
                .iter_mut()
                .find(|(field, _)| field.0 == id)
                .expect("voxel profile input");
            let name = input.value().to_string().trim().to_owned();
            registry.create_profile(id, &name).map(|()| {
                let (list, _) = lists
                    .iter()
                    .find(|(_, list)| list.0 == id)
                    .expect("voxel profiles");
                commands
                    .spawn_scene(profile_button(font.0.clone(), id, name))
                    .insert(ChildOf(list));
                input.clear();
            })
        }
    };
    let (_, mut text, mut node) = feedback
        .iter_mut()
        .find(|(row, _, _)| row.0 == id)
        .expect("voxel feedback");
    match result {
        Ok(()) => node.display = Display::None,
        Err(error) => {
            text.0 = error;
            node.display = Display::Flex;
        }
    }
}

pub(super) fn sync(
    registry: Res<AtomicVoxelRegistry>,
    mut details: Query<(&Details, &mut Text)>,
    mut buttons: Query<(Ref<Choice>, &mut Highlight)>,
) {
    if registry.is_changed() {
        for (row, mut text) in &mut details {
            let voxel = registry.definition(row.0).expect("loaded voxel");
            let (profile, _) = registry.profiles(row.0).expect("loaded profiles");
            let source = voxel.procedure_generator.as_deref().unwrap_or("None");
            let mode = if voxel.collider_model.is_some() {
                "override"
            } else {
                "inherited"
            };
            let collider = voxel.resolved_collider().expect("validated world collider");
            text.0 = format!(
                "{}  ·  #{}\nProfile: {profile}\nPlaceable: {}\nModels: {}\nProcedure generator: {source}\nCollider: {collider} ({mode})",
                voxel.name,
                row.0.0,
                voxel.placeable,
                voxel.models.join(", "),
            );
        }
    }
    for (choice, mut highlight) in &mut buttons {
        if !registry.is_changed() && !choice.is_added() {
            continue;
        }
        let voxel = registry.definition(choice.0).expect("loaded voxel");
        highlight.selected = match &choice.1 {
            Action::Create => false,
            Action::Select(name) => registry
                .profiles(choice.0)
                .is_some_and(|(current, _)| current == name),
            Action::Adjust(value) => match value {
                VoxelChoice::Models => voxel.procedure_generator.is_none(),
                VoxelChoice::DebugGenerator => voxel.procedure_generator.is_some(),
                VoxelChoice::InheritCollider => voxel.collider_model.is_none(),
                VoxelChoice::UnitCubeCollider => voxel.collider_model.is_some(),
            },
        };
    }
}
