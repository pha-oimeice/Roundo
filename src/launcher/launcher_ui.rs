//! Native launcher scene and in-place panel navigation.

use std::time::Duration;

use bevy::{
    app::AppExit,
    camera::visibility::VisibilitySystems,
    ecs::template::{EntityTemplate, FromTemplate, OptionTemplate},
    feathers::{
        FeathersPlugins,
        controls::{
            ButtonVariant, FeathersButton, FeathersDialog, FeathersDialogFooter, FeathersScrollbar,
        },
        dark_theme::create_dark_theme,
        display::{caption, label as feathers_label},
        focus::FocusIndicator,
        font_styles::InheritableFont,
        theme::UiTheme,
    },
    input_focus::{
        AutoFocus, FocusCause, FocusGained, InputFocus, InputFocusSystems,
        tab_navigation::{TabGroup, TabIndex},
    },
    picking::{
        events::{PointerClick, PointerDragEnd, PointerPress, PointerRelease},
        pointer::PointerButton,
    },
    prelude::*,
    scene::{Scene, SceneList},
    text::{EditableTextSystems, FontSourceTemplate, Underline},
    ui::UiTransform,
    ui_widgets::{
        Activate, Button, ControlOrientation, RequestClose, ScrollArea, ScrollIntoView,
        SelectedTab, Tab, TabActivation, TabList, ValueChange,
    },
};
use roundo_infrastructure::user_config::ClientSettingsConfig;

use super::{
    bundled_assets_root,
    config_store::ClientConfigStore,
    local_game::{LocalControl, LocalScreen},
};

mod attribute_editor;
mod category;
mod controls;
mod cursor_motion;
mod cursor_trail;
mod dev_panel;
mod directory;
mod factory_menu;
mod form;
mod game_debug;
mod game_menu;
mod general;
mod graphics;
mod highlight;
mod inventory;
mod local_saves;
mod markdown;
mod menu_icons;
mod menu_navigation;
mod menu_rail;
mod navigation_scrim;
mod pause_menu;
mod profiles;
mod remote_servers;
mod search;
mod structure_editor;
mod voxel_manager;

pub(crate) struct LauncherUiPlugin;

#[derive(Resource)]
struct LauncherFont(Handle<Font>);

#[derive(Resource)]
struct MenuEmojiFont(Handle<Font>);

impl Plugin for LauncherUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeathersPlugins,
            controls::ControlsPlugin,
            cursor_motion::CursorMotionPlugin,
            cursor_trail::CursorTrailPlugin,
            game_debug::GameDebugPlugin,
            game_menu::GameMenuPlugin,
            general::GeneralPlugin,
            graphics::GraphicsPlugin,
            local_saves::LocalSavesPlugin,
            menu_navigation::MenuNavigationPlugin,
            menu_rail::MenuRailPlugin,
            navigation_scrim::NavigationScrimPlugin,
            pause_menu::PauseMenuPlugin,
            profiles::ProfilesPlugin,
            remote_servers::RemoteDirectoryPlugin,
        ))
        .add_plugins((
            attribute_editor::AttributeEditorPlugin,
            dev_panel::DevPanelPlugin,
            factory_menu::FactoryMenuPlugin,
            inventory::InventoryUiPlugin,
            structure_editor::StructureEditorPlugin,
        ))
        .init_resource::<LauncherMenu>()
        .init_resource::<directory::DirectoryFeedback>()
        .insert_resource(UiTheme(create_dark_theme()))
        .add_observer(highlight::preserve_button_cursor)
        .add_systems(PostStartup, spawn_launcher_main_menu)
        .add_systems(OnExit(LocalScreen::Game), close_option_window)
        .add_systems(OnExit(LocalScreen::Launcher), reset_launcher_menu)
        .add_systems(Update, directory::sync_directory_feedback)
        .add_systems(
            Update,
            sync_launcher_panels
                .after(back_from_launcher_panel)
                .run_if(in_state(LocalScreen::Launcher)),
        )
        .configure_sets(PostUpdate, InputFocusSystems::FocusChangeEvents.after(EditableTextSystems))
        .add_systems(
            PostUpdate,
            (
                reset_hidden_option_tabs.after(VisibilitySystems::VisibilityPropagate),
                // Bevy derives each tab's Selected marker before focus change events.
                highlight::paint_highlights.after(InputFocusSystems::FocusChangeEvents),
            ),
        );
    }
}

#[derive(Clone, Copy, Component, Eq, PartialEq)]
enum LauncherPane {
    Start,
    Options,
    Profile,
}

#[derive(Clone, Component)]
struct LauncherPaneButton(LauncherPane);

#[derive(Clone, Component, Default)]
struct LauncherNavigationSidebar;

#[derive(Clone, Component, Default)]
struct LauncherNavigationButton;

#[derive(Clone, Component, Default)]
struct OptionWindow;

#[derive(Component, FromTemplate)]
struct LauncherTabBody(Entity);

#[derive(Component, FromTemplate)]
struct OptionTabList(Entity);

#[derive(Clone, Component, Default)]
struct LauncherRoot;

#[derive(Component, FromTemplate)]
struct QuitDialog(Entity);

#[derive(Resource, Clone, Copy, Default, PartialEq, Eq)]
enum LauncherMenu {
    #[default]
    S0,
    Right(LauncherPane),
    Quit { previous: Option<LauncherPane> },
    Dev(dev_panel::DevPage),
}

const BACKGROUND: Color = Color::srgb_u8(16, 21, 29);
const SIDEBAR: Color = Color::srgb_u8(24, 32, 43);
const DIVIDER: Color = Color::srgb_u8(58, 72, 89);
const OPTION_TITLE: &str = "Option";

const FONT_DATA_PATH: &str = "fonts/NotoSansSC.ttf";
const ROUNDO_TITLE_FONT_SIZE_PX: f32 = 60.0;
const LAUNCHER_SIDEBAR_INSET: Val = Val::Px(24.0);
const LAUNCHER_PANEL_GAP: Val = Val::Px(1.0);
const MENU_PANEL_INSET: Val = Val::Px(24.0);
const UI_MOTION_INTERVAL: Duration = Duration::from_millis(50);
const DIRECTORY_LEFT_GAP_PERCENT: f32 = 55.0;
const LAUNCHER_TAB_FONT_SIZE_PX: f32 = 20.0;

fn load_bundled_font(world: &mut World, path: &str) -> Handle<Font> {
    let font_path = bundled_assets_root().join(path);
    let font_data = std::fs::read(&font_path).unwrap_or_else(|error| {
        panic!(
            "failed to read bundled font {}: {error}",
            font_path.display()
        )
    });
    world
        .resource_mut::<Assets<Font>>()
        .add(Font::from_bytes(font_data))
}

fn spawn_launcher_main_menu(world: &mut World) {
    let font = load_bundled_font(world, FONT_DATA_PATH);
    world.insert_resource(LauncherFont(font.clone()));
    let emoji_font = load_bundled_font(world, "fonts/NotoEmoji[wght].ttf");
    world.insert_resource(MenuEmojiFont(emoji_font.clone()));
    let start = launcher_start_tabs_scene(&font, &emoji_font);
    let profiles = profiles::profile_list_scene(world, font.clone(), emoji_font.clone());
    let dev = dev_panel::scene(font.clone(), emoji_font.clone(), world.resource());
    let options = option_window_scene(
        world.resource::<ClientConfigStore>().settings(),
        &font,
        &emoji_font,
    );
    world
        .spawn_scene(bsn! {
            LauncherRoot
            Node { width: percent(100), height: percent(100), column_gap: LAUNCHER_PANEL_GAP }
            BackgroundColor(DIVIDER)
            TabGroup
            Children [
                @menu_panel_dock_scene()
                BackgroundColor(BACKGROUND)
                Children [
                    @launcher_directory_panel_scene(LauncherPane::Start, start)
                    --
                    @launcher_directory_panel_scene(LauncherPane::Profile, profiles)
                ]
                --
                @launcher_navigation_sidebar_scene(font.clone(), emoji_font.clone())
                --
                @{dev}
            ]
        })
        .expect("spawn launcher scene");
    world
        .spawn_scene(options)
        .expect("spawn shared Option window");
}

fn menu_panel_dock_scene() -> impl Scene {
    bsn! {
        Node {
            flex_grow: 1.0, flex_basis: px(0), min_width: px(0),
            justify_content: JustifyContent::FlexEnd, padding: {UiRect::all(MENU_PANEL_INSET)},
        }
        Pickable::IGNORE
    }
}

fn floating_menu_panel_scene(gap_percent: f32) -> impl Scene {
    bsn! {
        Node {
            width: percent(100.0 - gap_percent), min_width: px(0), min_height: px(0),
            flex_direction: FlexDirection::Column,
            padding: {UiRect::all(MENU_PANEL_INSET)}, border: {UiRect::all(LAUNCHER_PANEL_GAP)},
            border_radius: {BorderRadius::all(px(8))}, overflow: {Overflow::clip()},
        }
        BackgroundColor(BACKGROUND)
        BorderColor::all(DIVIDER)
    }
}

fn launcher_directory_card_scene(gap_percent: f32, content: impl Scene) -> impl Scene {
    bsn! {
        @floating_menu_panel_scene(gap_percent)
        Node { display: Display::None }
        Visibility::Hidden
        Children [ @{content} ]
    }
}

fn launcher_directory_panel_scene(pane: LauncherPane, content: impl Scene) -> impl Scene {
    bsn! { @launcher_directory_card_scene(DIRECTORY_LEFT_GAP_PERCENT, content) pane }
}

fn launcher_label_with_font(font: Handle<Font>, text: impl Into<String>, size: f32) -> impl Scene {
    bsn! {
        @feathers_label(text)
        TextFont { font: {FontSourceTemplate::Handle(font.into())}, font_size: FontSize::Px(size) }
    }
}

fn panel_heading_scene(font: Handle<Font>, title: &'static str) -> impl Scene {
    bsn! {
        @launcher_label_with_font(font, title, 16.0)
        TextLayout::no_wrap()
        Pickable::IGNORE
        Underline
        Node { align_self: AlignSelf::FlexStart, flex_shrink: 0.0 }
    }
}

fn list_button(name: impl Into<String>) -> impl Scene {
    list_button_with_hit_insets(name, UiRect::ZERO)
}

fn list_button_with_hit_insets(name: impl Into<String>, insets: UiRect) -> impl Scene {
    bsn! {
        Button
        TabIndex(0)
        FocusIndicator
        highlight::Highlight
        AccessibleLabel({name.into()})
        Pickable::IGNORE
        Node { align_items: AlignItems::Center, justify_content: JustifyContent::Center, flex_shrink: 0.0 }
        Children [
            @primary_pointer_target_scene()
            Node { left: {insets.left}, right: {insets.right}, top: {insets.top}, bottom: {insets.bottom} }
        ]
    }
}

fn list_label(font: Handle<Font>, name: impl Into<String>, size: f32) -> impl Scene {
    bsn! {
        @launcher_label_with_font(font, name, size)
        TextLayout::no_wrap()
        Pickable::IGNORE
    }
}

fn show_node(node: &mut Node, visibility: &mut Visibility, show: bool) {
    let (display, value) = if show {
        (Display::Flex, Visibility::Inherited)
    } else {
        (Display::None, Visibility::Hidden)
    };
    if node.display != display {
        node.display = display;
    }
    if *visibility != value {
        *visibility = value;
    }
}

fn content_header_divider_scene() -> impl Scene {
    bsn! {
        Node { width: percent(100), height: px(1), flex_shrink: 0.0 }
        BackgroundColor(DIVIDER)
    }
}

fn launcher_start_tabs_scene(font: &Handle<Font>, emoji_font: &Handle<Font>) -> impl Scene + use<> {
    let local = local_saves::local_save_list_scene(font.clone(), emoji_font.clone());
    let remote = remote_servers::remote_server_list_scene(font.clone(), emoji_font.clone());
    let font = font.clone();
    bsn! {
        @launcher_tabbed_content_layout_scene()
        Children [
            @launcher_tab_list_scene(#LocalTab)
            Children [
                #LocalTab
                @launcher_tab_header_scene(font.clone(), "Local", #LocalDirectory)
                --
                @launcher_tab_header_scene(font, "Remote", #RemoteDirectory)
            ]
            --
            @content_header_divider_scene()
            --
            #LocalDirectory
            @{local}
            --
            #RemoteDirectory
            @{remote}
            Node { display: Display::None }
            Visibility::Hidden
        ]
    }
}

fn launcher_tabbed_content_layout_scene() -> impl Scene {
    bsn! {
        Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, min_height: px(0), row_gap: px(12) }
    }
}

fn launcher_tab_list_scene(initial_tab: EntityTemplate) -> impl Scene {
    bsn! {
        Node { column_gap: px(8), flex_shrink: 0.0 }
        TabList { activation: TabActivation::Automatic }
        SelectedTab({OptionTemplate::Some(initial_tab)})
        on(show_selected_launcher_tab_body)
    }
}

fn launcher_tab_header_scene(
    font: Handle<Font>,
    title: &'static str,
    body: EntityTemplate,
) -> impl Scene {
    bsn! {
        Tab
        LauncherTabBody(body)
        FocusIndicator
        highlight::Highlight
        Node {
            min_width: px(88),
            height: px(42), flex_shrink: 0.0,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            padding: {UiRect::horizontal(px(12))},
        }
        Children [
            @launcher_label_with_font(font, title, LAUNCHER_TAB_FONT_SIZE_PX)
            Pickable::IGNORE
        ]
    }
}

fn show_selected_launcher_tab_body(
    event: On<ValueChange<Option<Entity>>>,
    mut tab_lists: Query<(&Children, &mut SelectedTab), With<TabList>>,
    tabs: Query<&LauncherTabBody, With<Tab>>,
    mut bodies: Query<(&mut Node, &mut Visibility), Without<Tab>>,
) {
    let (children, mut selection) = tab_lists.get_mut(event.source).expect("launcher tab list");
    let selected = event
        .value
        .filter(|tab| children.contains(tab) && tabs.contains(*tab))
        .expect("selection must name a tab in this launcher tab list");
    if selection.0 == Some(selected) {
        return;
    }
    selection.0 = Some(selected);
    for tab in children.iter() {
        let body = tabs.get(tab).expect("launcher tab header");
        let (mut node, mut visibility) = bodies.get_mut(body.0).expect("launcher tab body");
        show_node(&mut node, &mut visibility, tab == selected);
    }
}

fn option_window_scene(
    settings: &ClientSettingsConfig,
    font: &Handle<Font>,
    emoji: &Handle<Font>,
) -> impl Scene + use<> {
    let tabs = option_tabs_scene(settings, font, emoji);
    bsn! {
        OptionWindow
        GlobalZIndex(1)
        Node {
            position_type: PositionType::Absolute, display: Display::None,
            left: px(0), right: px(0), top: px(0), bottom: px(0),
        }
        Visibility::Hidden
        Pickable::IGNORE
        TabGroup
        Children [
            @menu_panel_dock_scene()
            Children [
                @floating_menu_panel_scene(15.0)
                Children [ @{tabs} ]
            ]
        ]
    }
}

fn option_tabs_scene(
    settings: &ClientSettingsConfig,
    font: &Handle<Font>,
    emoji: &Handle<Font>,
) -> impl Scene + use<> {
    let [general, controls, misc] = option_tab_bodies(settings, font, emoji);
    let font = font.clone();
    bsn! {
        @launcher_tabbed_content_layout_scene()
        Children [
            Node { flex_direction: FlexDirection::Column, flex_shrink: 0.0, padding: {UiRect::bottom(px(10))} }
            Children [
                #OptionTabList
                @launcher_tab_list_scene(#GeneralTab)
                OptionTabList(#GeneralTab)
                Node { min_width: px(0), overflow: {Overflow { y: OverflowAxis::Clip, ..Overflow::scroll_x() }} }
                ScrollArea
                on(reveal_focused_tab)
                Children [
                    #GeneralTab
                    @launcher_tab_header_scene(font.clone(), "General", #GeneralSettings)
                    --
                    @launcher_tab_header_scene(font.clone(), "Controls", #ControlSettings)
                    --
                    @launcher_tab_header_scene(font, "Misc", #MiscSettings)
                ]
                --
                @FeathersScrollbar { @target: #OptionTabList, @orientation: ControlOrientation::Horizontal }
                Node { position_type: PositionType::Absolute, left: px(0), right: px(0), bottom: px(0), height: px(8) }
            ]
            --
            @content_header_divider_scene()
            --
            #GeneralSettings @{general}
            --
            #ControlSettings @{controls}
            --
            #MiscSettings @{misc}
        ]
    }
}

fn option_tab_bodies(
    settings: &ClientSettingsConfig,
    font: &Handle<Font>,
    emoji: &Handle<Font>,
) -> [impl Scene + use<>; 3] {
    let general: Box<dyn Scene> = Box::new(general::general_scene(
        settings,
        font.clone(),
        emoji.clone(),
    ));
    let controls: Box<dyn Scene> = Box::new(controls::controls_scene(
        settings,
        font.clone(),
        emoji.clone(),
    ));
    let misc: Box<dyn Scene> = Box::new(launcher_label_with_font(
        font.clone(),
        "No other settings available.",
        18.0,
    ));
    let contents = [(true, general), (false, controls), (false, misc)];
    contents.map(|(initially_selected, content)| {
        let (display, visibility) = if initially_selected {
            (Display::Flex, Visibility::Inherited)
        } else {
            (Display::None, Visibility::Hidden)
        };
        bsn! {
            Node { display, flex_direction: FlexDirection::Column, flex_grow: 1.0, min_height: px(0) }
            visibility
            Children [ @{content} ]
        }
    })
}

fn reveal_focused_tab(event: On<FocusGained>, mut commands: Commands) {
    if event.cause == FocusCause::Navigated {
        commands.trigger(ScrollIntoView {
            entity: event.entity,
        });
    }
}

fn reset_hidden_option_tabs(
    mut lists: Query<
        (
            Entity,
            &InheritedVisibility,
            &OptionTabList,
            &SelectedTab,
            &mut ScrollPosition,
        ),
        Changed<InheritedVisibility>,
    >,
    mut commands: Commands,
) {
    for (entity, visibility, default_tab, selection, mut scroll) in &mut lists {
        if !visibility.get() {
            scroll.0 = Vec2::ZERO;
            if selection.0 != Some(default_tab.0) {
                commands.trigger(ValueChange::<Option<Entity>> {
                    source: entity,
                    value: Some(default_tab.0),
                    is_final: true,
                });
            }
        }
    }
}

fn launcher_scroll_area_scene(contents: impl SceneList) -> impl Scene {
    bsn! {
        @vertical_scroll_frame_scene()
        Children [
            #LauncherScroll
            @vertical_scroll_viewport_scene()
            Node { row_gap: px(12) }
            Children [ {contents} ]
            --
            @vertical_scrollbar_scene(#LauncherScroll)
        ]
    }
}

fn vertical_scroll_frame_scene() -> impl Scene {
    bsn! {
        Node { flex_grow: 1.0, min_width: px(0), min_height: px(0), padding: {UiRect::right(px(10))} }
    }
}

fn vertical_scroll_viewport_scene() -> impl Scene {
    bsn! {
        Node {
            flex_direction: FlexDirection::Column, flex_grow: 1.0,
            min_width: px(0), min_height: px(0),
            overflow: {Overflow { x: OverflowAxis::Clip, ..Overflow::scroll_y() }},
        }
        ScrollArea
    }
}

fn vertical_scrollbar_scene(target: EntityTemplate) -> impl Scene {
    bsn! {
        @FeathersScrollbar { @target: target, @orientation: ControlOrientation::Vertical }
        Node { position_type: PositionType::Absolute, right: px(0), top: px(0), bottom: px(0), width: px(8) }
    }
}

fn launcher_sidebar_scene(
    font: Handle<Font>,
    subtitle: impl SceneList,
    contents: impl SceneList,
) -> impl Scene {
    bsn! {
        // Keep the title's intrinsic width plus padding, regardless of window width.
        Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 0.0, flex_shrink: 0.0,
            padding: {UiRect { bottom: px(82), ..UiRect::all(LAUNCHER_SIDEBAR_INSET) }},
        }
        Children [
            Node { height: percent(40), flex_direction: FlexDirection::Column, justify_content: JustifyContent::Center }
            Pickable::IGNORE
            Children [
                Node { justify_content: JustifyContent::Center }
                Pickable::IGNORE
                Children [
                    @list_label(font, "Roundo", ROUNDO_TITLE_FONT_SIZE_PX)
                    --
                    {subtitle}
                ]
            ]
            --
            {contents}
        ]
    }
}

fn launcher_navigation_sidebar_scene(font: Handle<Font>, emoji_font: Handle<Font>) -> impl Scene {
    let start_button = LauncherPaneButton(LauncherPane::Start);
    let option_button = LauncherPaneButton(LauncherPane::Options);
    let profile_button = LauncherPaneButton(LauncherPane::Profile);
    let toolbar = bsn_list! {
        Node {
            position_type: PositionType::Absolute, left: px(0), right: px(0), bottom: px(15),
            padding: {UiRect::horizontal(LAUNCHER_SIDEBAR_INSET)},
            flex_direction: FlexDirection::Column,
            row_gap: px(12),
        }
        Pickable::IGNORE
        Children [
            @navigation_scrim::scene(font.clone())
            --
            Node { justify_content: JustifyContent::SpaceBetween }
            Pickable::IGNORE
            Children [
                @launcher_navigation_button_scene(emoji_font.clone(), "Start", menu_icons::PLAY)
                start_button
                on(show_launcher_panel)
                --
                @launcher_navigation_button_scene(emoji_font.clone(), OPTION_TITLE, menu_icons::OPTION)
                option_button
                on(show_launcher_panel)
                --
                @launcher_navigation_button_scene(emoji_font.clone(), "Profile", menu_icons::PROFILE)
                profile_button
                on(show_launcher_panel)
                --
                @launcher_navigation_button_scene(emoji_font, "Quit", menu_icons::QUIT)
                on(open_quit_confirmation)
            ]
        ]
    };
    let subtitle = bsn_list! { @launcher_profile_name_scene(font.clone()) };
    bsn! {
        @launcher_sidebar_scene(font, subtitle, toolbar)
        LauncherNavigationSidebar
        BackgroundColor(SIDEBAR)
    }
}

fn launcher_profile_name_scene(font: Handle<Font>) -> impl Scene {
    // Noto Sans SC only has an upright face in the bundle. UiTransform has no shear,
    // so compose two centered transforms whose product is the horizontal oblique shear.
    let shear = -12.0_f32.to_radians().tan();
    let left_rotation = 0.5 * (2.0 * shear).atan2(shear * shear);
    let right_rotation = -0.5 * (2.0 * shear).atan2(-shear * shear);
    let stretch = (shear.abs() * 0.5).hypot(1.0) + shear.abs() * 0.5;
    let outer = UiTransform {
        rotation: Rot2::radians(left_rotation),
        scale: Vec2::new(stretch, stretch.recip()),
        ..Default::default()
    };
    let inner = UiTransform::from_rotation(Rot2::radians(right_rotation));
    bsn! {
        Node {
            position_type: PositionType::Absolute, top: percent(100), left: px(0), right: px(0),
            flex_direction: FlexDirection::Column, padding: {UiRect::top(px(6))},
        }
        Pickable::IGNORE
        Children [
            Node { flex_direction: FlexDirection::Column, align_items: AlignItems::Stretch }
            Pickable::IGNORE
            outer
            Children [
                @launcher_label_with_font(font, profiles::GUEST_NAME, 20.0)
                profiles::SelectedProfileName
                TextLayout { justify: Justify::Center, linebreak: LineBreak::AnyCharacter }
                Pickable::IGNORE
                inner
            ]
        ]
    }
}

fn launcher_navigation_button_scene(
    font: Handle<Font>,
    title: &'static str,
    icon: &'static str,
) -> impl Scene {
    bsn! {
        @FeathersButton
        LauncherNavigationButton
        AccessibleLabel(title)
        Pickable::IGNORE
        Node { width: px(48), height: px(48), flex_shrink: 0.0, padding: UiRect::ZERO }
        Children [
            @menu_emoji_scene(font, icon, 27.0)
            --
            @primary_pointer_target_scene()
        ]
    }
}

// Feathers buttons accept all pointer buttons. Filter on the hit target before events reach the widget.
fn primary_pointer_target_scene() -> impl Scene {
    bsn! {
        Node { position_type: PositionType::Absolute, top: px(0), right: px(0), bottom: px(0), left: px(0) }
        on(|mut event: On<PointerPress>| {
            if event.button != PointerButton::Primary { event.propagate(false); }
        })
        on(|mut event: On<PointerRelease>| {
            if event.button != PointerButton::Primary { event.propagate(false); }
        })
        on(|mut event: On<PointerClick>| {
            if event.button != PointerButton::Primary { event.propagate(false); }
        })
        on(|mut event: On<PointerDragEnd>| {
            if event.button != PointerButton::Primary { event.propagate(false); }
        })
    }
}

fn menu_emoji_scene(font: Handle<Font>, emoji: &'static str, size: f32) -> impl Scene {
    bsn! {
        Text({emoji.to_owned()})
        TextFont { font: {FontSourceTemplate::Handle(font.into())}, font_size: FontSize::Px(size) }
        Pickable::IGNORE
    }
}

fn open_quit_confirmation(
    event: On<Activate>,
    screen: Res<State<LocalScreen>>,
    mut menu: ResMut<LauncherMenu>,
    mut commands: Commands,
    root: Single<Entity, With<LauncherRoot>>,
    font: Res<LauncherFont>,
) {
    if *screen.get() != LocalScreen::Launcher {
        return;
    }
    let previous = match *menu {
        LauncherMenu::S0 => None,
        LauncherMenu::Right(pane) => Some(pane),
        _ => return,
    };
    *menu = LauncherMenu::Quit { previous };
    commands
        .spawn_scene(quit_confirmation_dialog_scene(*root, event.entity, font.0.clone()))
        .insert(DespawnOnExit(LocalScreen::Launcher));
}

fn quit_confirmation_dialog_scene(
    parent: Entity,
    opener: Entity,
    font: Handle<Font>,
) -> impl Scene {
    let confirm_font = font.clone();
    let contents = bsn_list! {
        Node { flex_direction: FlexDirection::Column, padding: {UiRect::all(px(12))} }
        Children [ @launcher_label_with_font(font.clone(), "Are you sure you want to quit Roundo?", 22.0) ]
        --
        @FeathersDialogFooter
        Children [
            @FeathersButton { @caption: bsn! { @caption("Cancel") } }
            InheritableFont { font: {font.clone()}, font_size: FontSize::Px(16.0) }
            AutoFocus
            on(request_quit_dialog_close_on_cancel)
            --
            @FeathersButton { @caption: bsn! { @caption("Quit") }, @variant: ButtonVariant::Primary }
            InheritableFont { font: confirm_font, font_size: FontSize::Px(16.0) }
            on(exit_application)
        ]
    };
    let contents: Box<dyn SceneList> = Box::new(contents);
    bsn! {
        @FeathersDialog { @contents: contents, @width: px(360) }
        QuitDialog(opener)
        ChildOf(parent)
        BackgroundColor({Color::srgba(0.0, 0.0, 0.0, 0.6)})
        on(dismiss_quit_dialog_and_restore_button_focus)
    }
}

fn back_from_launcher_panel(
    back: Res<menu_navigation::MenuBack>,
    mut menu: ResMut<LauncherMenu>,
    dialog: Option<Single<Entity, With<QuitDialog>>>,
    pane_buttons: Query<(Entity, &LauncherPaneButton)>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if !back.0 {
        return;
    }
    match *menu {
        LauncherMenu::S0 => return,
        LauncherMenu::Quit { .. } => {
            if let Some(dialog) = dialog {
                commands.trigger(RequestClose { source: *dialog });
            }
            return;
        }
        LauncherMenu::Right(pane) => {
            let (opener, _) = pane_buttons.iter().find(|(_, button)| button.0 == pane)
                .expect("launcher panel opener");
            focus.set(opener, FocusCause::Auto);
        }
        LauncherMenu::Dev(_) => {}
    }
    *menu = LauncherMenu::S0;
}

fn request_quit_dialog_close_on_cancel(event: On<Activate>, mut commands: Commands) {
    commands.trigger(RequestClose {
        source: event.entity,
    });
}

fn dismiss_quit_dialog_and_restore_button_focus(
    mut event: On<RequestClose>,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
    mut back: ResMut<menu_navigation::MenuBack>,
    mut menu: ResMut<LauncherMenu>,
    dialog: Single<(Entity, &QuitDialog)>,
) {
    event.propagate(false);
    let LauncherMenu::Quit { previous } = *menu else { return };
    // A dialog close must not also back out of the underlying panel.
    back.0 = false;
    *menu = previous.map_or(LauncherMenu::S0, LauncherMenu::Right);
    let (dialog, opener) = *dialog;
    commands.entity(dialog).try_despawn();
    focus.set(opener.0, FocusCause::Auto);
}

fn exit_application(_: On<Activate>, mut exit: MessageWriter<AppExit>) {
    exit.write(AppExit::Success);
}

fn open_option_window(
    _: On<Activate>,
    screen: Res<State<LocalScreen>>,
    control: Res<LocalControl>,
    option: Single<(&mut Node, &mut Visibility), With<OptionWindow>>,
    manual: Single<
        (&mut Node, &mut Visibility),
        (With<pause_menu::ManualPage>, Without<OptionWindow>),
    >,
) {
    let (mut node, mut visibility) = option.into_inner();
    if *screen.get() != LocalScreen::Game
        || *control != LocalControl::PauseMenu
        || node.display != Display::None
    {
        return;
    }
    let (mut manual, mut manual_visibility) = manual.into_inner();
    show_node(&mut manual, &mut manual_visibility, false);
    node.right = px(menu_rail::WIDTH_PX);
    show_node(&mut node, &mut visibility, true);
}

fn show_launcher_panel(
    event: On<Activate>,
    screen: Res<State<LocalScreen>>,
    mut menu: ResMut<LauncherMenu>,
    buttons: Query<&LauncherPaneButton>,
) {
    if *screen.get() == LocalScreen::Launcher && matches!(*menu, LauncherMenu::S0 | LauncherMenu::Right(_)) {
        let selected = buttons.get(event.entity).expect("launcher panel button").0;
        *menu = LauncherMenu::Right(selected);
    }
}

fn sync_launcher_panels(
    menu: Res<LauncherMenu>,
    navigation: Single<
        (Entity, &mut Node, &mut Visibility, &ComputedNode),
        (
            With<LauncherNavigationSidebar>,
            Without<OptionWindow>,
            Without<LauncherPane>,
        ),
    >,
    option: Single<(&mut Node, &mut Visibility), With<OptionWindow>>,
    mut panes: Query<(&LauncherPane, &mut Node, &mut Visibility), Without<OptionWindow>>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
) {
    let (navigation, mut node, mut visibility, layout) = navigation.into_inner();
    let show_navigation = !matches!(*menu, LauncherMenu::Dev(_));
    let selected = match *menu {
        LauncherMenu::Right(pane) => Some(pane),
        LauncherMenu::Quit { previous } => previous,
        _ => None,
    };
    if !show_navigation
        && node.display != Display::None
        && focus.get().is_some_and(|entity| {
            entity == navigation
                || parents.iter_ancestors(entity).any(|parent| parent == navigation)
        })
    {
        focus.clear();
    }
    show_node(&mut node, &mut visibility, show_navigation);
    let (mut option_node, mut option_visibility) = option.into_inner();
    let show_options = selected == Some(LauncherPane::Options);
    if show_options {
        // The shared Option window is an overlay; leave the live launcher sidebar unobstructed.
        let right = px(layout.size().x * layout.inverse_scale_factor());
        if option_node.right != right {
            option_node.right = right;
        }
    }
    show_node(&mut option_node, &mut option_visibility, show_options);
    for (&pane, mut node, mut visibility) in &mut panes {
        show_node(&mut node, &mut visibility, selected == Some(pane));
    }
}

fn reset_launcher_menu(
    mut menu: ResMut<LauncherMenu>,
    option: Single<(&mut Node, &mut Visibility), With<OptionWindow>>,
) {
    *menu = LauncherMenu::S0;
    close_option_window(option);
}

fn close_option_window(mut option: Single<(&mut Node, &mut Visibility), With<OptionWindow>>) {
    if option.0.display != Display::None {
        option.0.display = Display::None;
        *option.1 = Visibility::Hidden;
    }
}
