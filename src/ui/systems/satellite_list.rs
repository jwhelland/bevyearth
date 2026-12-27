//! Recycle a small window of rows. NORAD IDs own the state. Padding in the
//! content column stands in for offscreen rows and keeps the scrollbar stable.
use super::*;
use bevy::ui::Pressed;
use std::ops::Range;

const ROW_HEIGHT: f32 = 32.0;
const INSET: f32 = 4.0;
const OVERSCAN: usize = 3;
const COLUMN_GAP: f32 = 4.0;
const VIEWPORT_HEIGHT: f32 = 240.0;
const NORAD_WIDTH: f32 = 84.0;
const STATUS_WIDTH: f32 = 60.0;
const TOGGLE_WIDTH: f32 = 24.0;
const REMOVE_WIDTH: f32 = 24.0;
// Approximate Orbitron text width for initial sizing. Clipping handles wider
// glyphs, the panel width limit and manual resizing.
const NAME_CHAR_WIDTH: f32 = 8.5;
const FIXED_WIDTH: f32 =
    80.0 + NORAD_WIDTH + STATUS_WIDTH + 2.0 * TOGGLE_WIDTH + REMOVE_WIDTH + 5.0 * COLUMN_GAP;

#[derive(Component)]
pub(super) struct SatelliteList;

#[derive(Component)]
struct ListContent;

#[derive(Component)]
struct NamePreview;

// The header and viewport share a column so the scrollbar never shifts the
// headings relative to the rows.
pub(super) fn spawn_list(section: &mut ChildSpawnerCommands, font: Handle<Font>) {
    section
        .spawn((
            Node {
                column_gap: Val::Px(6.0),
                align_items: AlignItems::FlexEnd,
                width: Val::Percent(100.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            ThemedText,
        ))
        .with_children(|container| {
            let mut list = Entity::PLACEHOLDER;
            container
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(6.0),
                        flex_grow: 1.0,
                        flex_basis: Val::Px(0.0),
                        min_width: Val::Px(0.0),
                        ..default()
                    },
                    ThemedText,
                ))
                .with_children(|column| {
                    spawn_header(column, font);
                    list = spawn_viewport(column);
                });
            spawn_scrollbar(container, list, VIEWPORT_HEIGHT);
        });
    spawn_styled_text(
        section,
        "",
        LabelStyle::accent(11.0),
        (
            NamePreview,
            Node {
                min_height: Val::Px(16.0),
                ..default()
            },
        ),
    );
}

fn column_node(width: f32) -> Node {
    Node {
        width: Val::Px(width),
        min_width: Val::Px(0.0),
        ..default()
    }
}

fn status_node() -> Node {
    Node {
        min_width: Val::Px(50.0),
        ..column_node(STATUS_WIDTH)
    }
}

fn spawn_header(parent: &mut ChildSpawnerCommands, font: Handle<Font>) {
    parent
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(COLUMN_GAP),
                padding: UiRect::horizontal(Val::Px(INSET)),
                width: Val::Percent(100.0),
                ..default()
            },
            InheritableFont {
                font,
                font_size: FontSize::Px(10.0),
                ..default()
            },
        ))
        .with_children(|header| {
            header.spawn((Text::new("NORAD"), ThemedText, column_node(NORAD_WIDTH)));
            spawn_name_cell(header, "Name");
            header.spawn((Text::new("Status"), ThemedText, status_node()));
            for label in ["G.T.", "Trail"] {
                header.spawn((Text::new(label), ThemedText, column_node(TOGGLE_WIDTH)));
            }
            header.spawn(column_node(REMOVE_WIDTH));
        });
}

fn spawn_name_cell(row: &mut ChildSpawnerCommands, name: &str) -> Entity {
    // Bevy clips descendants, so the label must be inside the clipping node.
    let mut cell = row.spawn((
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(50.0),
            min_width: Val::Px(0.0),
            overflow: Overflow::clip(),
            ..default()
        },
        Pickable::IGNORE,
        ThemedText,
    ));
    let mut label = Entity::PLACEHOLDER;
    cell.with_children(|parent| {
        label = parent
            .spawn((Text::new(name), TextLayout::no_wrap(), ThemedText))
            .id();
    });
    label
}

fn spawn_viewport(parent: &mut ChildSpawnerCommands) -> Entity {
    parent
        .spawn((
            Node {
                width: Val::Percent(100.0),
                min_width: Val::Px(0.0),
                height: Val::Px(VIEWPORT_HEIGHT),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ScrollPosition::default(),
            RelativeCursorPosition::default(),
            ThemedText,
            SatelliteList,
        ))
        .with_children(|parent| {
            parent.spawn((
                ListContent,
                Node {
                    flex_shrink: 0.0,
                    flex_direction: FlexDirection::Column,
                    width: Val::Percent(100.0),
                    ..default()
                },
                Pickable::IGNORE,
                ThemedText,
            ));
        })
        .id()
}

fn window(count: usize, height: f32, offset: &mut f32) -> Range<usize> {
    let extent = count as f32 * ROW_HEIGHT + 2.0 * INSET;
    *offset = offset.clamp(0.0, (extent - height).max(0.0));
    let first = ((*offset - INSET) / ROW_HEIGHT).floor() as usize;
    let end = ((*offset + height - INSET) / ROW_HEIGHT).ceil() as usize;
    first.saturating_sub(OVERSCAN)..count.min(end + OVERSCAN)
}

#[derive(Default)]
pub(super) struct ListState {
    ids: Vec<u32>,
    rows: Vec<Row>,
    last_focus: Option<Entity>,
}

struct Row {
    root: Entity,
    norad: u32,
    tracking: bool,
    track_btn: Entity,
    name_text: Entity,
    status_text: Entity,
    ground_track_chk: Entity,
    trail_chk: Entity,
    remove_button: Entity,
}

impl Row {
    fn controls(&self) -> [Entity; 4] {
        [
            self.track_btn,
            self.ground_track_chk,
            self.trail_chk,
            self.remove_button,
        ]
    }

    fn focused(&self, focus: &InputFocus) -> bool {
        focus.get().is_some_and(|id| self.controls().contains(&id))
    }
}

type ContentQuery<'w, 's> =
    Query<'w, 's, (Entity, &'static mut Node), (With<ListContent>, Without<SatellitesListSection>)>;

#[derive(SystemParam)]
pub(super) struct ListWidgets<'w, 's> {
    section: Query<'w, 's, &'static Node, With<SatellitesListSection>>,
    viewport:
        Query<'w, 's, (&'static ComputedNode, &'static mut ScrollPosition), With<SatelliteList>>,
    content: ContentQuery<'w, 's>,
    children: Query<'w, 's, &'static Children>,
    texts: Query<'w, 's, (&'static mut Text, Option<&'static mut TextColor>)>,
    preview: Query<'w, 's, Entity, With<NamePreview>>,
    cursors: Query<'w, 's, &'static RelativeCursorPosition>,
    checked: Query<'w, 's, (), With<Checked>>,
    pressed: Query<'w, 's, (), With<Pressed>>,
    focus: ResMut<'w, InputFocus>,
    changed_names: Query<'w, 's, (), Changed<SatelliteName>>,
}

impl ListWidgets<'_, '_> {
    fn set_text(&mut self, id: Entity, value: &str) {
        if let Ok((mut label, _)) = self.texts.get_mut(id)
            && label.0 != value
        {
            label.0 = value.to_owned();
        }
    }

    fn bind(&mut self, commands: &mut Commands, row: &mut Row, norad: u32, tracking: bool) {
        if row.norad == norad && row.tracking == tracking {
            return;
        }
        if row.norad != norad {
            for (id, action) in [
                (row.track_btn, SatelliteAction::Track),
                (row.remove_button, SatelliteAction::Remove),
            ] {
                commands
                    .entity(id)
                    .insert(SatelliteActionButton { norad, action });
            }
            for (id, kind) in [
                (row.ground_track_chk, SatelliteToggleKind::GroundTrack),
                (row.trail_chk, SatelliteToggleKind::Trail),
            ] {
                commands.entity(id).insert(SatelliteToggle { norad, kind });
            }
            row.norad = norad;
        }
        if row.tracking != tracking {
            commands
                .entity(row.track_btn)
                .insert(ButtonVariant::selected(tracking));
            row.tracking = tracking;
        }
        if let Ok(children) = self.children.get(row.track_btn) {
            let label = track_label(norad, tracking);
            for child in children.iter() {
                if let Ok((mut text, _)) = self.texts.get_mut(child) {
                    text.0.clone_from(&label);
                }
            }
        }
    }
}

fn track_label(norad: u32, tracking: bool) -> String {
    if tracking {
        format!("> {norad}")
    } else {
        norad.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update_satellite_list(
    mut state: Local<ListState>,
    ui: Res<UIState>,
    mut layout: ResMut<UiLayoutState>,
    index: Res<NoradIndex>,
    satellites: SatListQuery<'_, '_>,
    selected: Res<SelectedSatellite>,
    mut widgets: ListWidgets,
    mut commands: Commands,
) {
    if !ui.show_right_panel
        || !widgets
            .section
            .single()
            .is_ok_and(|n| n.display == Display::Flex)
    {
        for row in state.rows.drain(..) {
            if row.focused(&widgets.focus) {
                widgets.focus.clear();
            }
            commands.entity(row.root).despawn();
        }
        state.ids.clear();
        state.last_focus = None;
        return;
    }

    let membership_changed = index.is_changed() || state.ids.len() != index.map.len();
    if membership_changed {
        state.ids.clear();
        state.ids.extend(index.map.keys().copied());
        state.ids.sort_unstable();
    }
    if membership_changed || !widgets.changed_names.is_empty() {
        let width = satellites
            .iter()
            .filter_map(|(_, name, ..)| name)
            .map(|name| name.0.chars().count())
            .max()
            .unwrap_or(0);
        let target = (FIXED_WIDTH + width as f32 * NAME_CHAR_WIDTH)
            .clamp(layout.right_panel_min_px, layout.right_panel_max_px);
        if layout.right_panel_width_px < target {
            layout.right_panel_width_px = target;
        }
    }

    let Ok((viewport, mut scroll)) = widgets.viewport.single_mut() else {
        return;
    };
    let height = viewport.size().y * viewport.inverse_scale_factor();
    if height <= 0.0 {
        return;
    }
    let mut offset = scroll.0.y;
    // Tab and arrow navigation can land on an overscan row. Reveal it while
    // allowing subsequent wheel and scrollbar input to move away freely.
    if (state.last_focus != widgets.focus.get() || membership_changed)
        && let Some(row) = state.rows.iter().find(|r| r.focused(&widgets.focus))
        && let Ok(i) = state.ids.binary_search(&row.norad)
    {
        let top = INSET + i as f32 * ROW_HEIGHT;
        offset = offset.min(top).max(top + ROW_HEIGHT - height);
    }
    let range = window(state.ids.len(), height, &mut offset);
    if scroll.0.y != offset {
        scroll.0.y = offset;
    }
    let Ok((parent, mut content)) = widgets.content.single_mut() else {
        return;
    };
    let padding = UiRect::new(
        Val::Px(INSET),
        Val::Px(INSET),
        Val::Px(INSET + range.start as f32 * ROW_HEIGHT),
        Val::Px(INSET + (state.ids.len() - range.end) as f32 * ROW_HEIGHT),
    );
    if content.padding != padding {
        content.padding = padding;
    }
    let ListState {
        ids,
        rows,
        last_focus,
    } = &mut *state;
    let wanted = &ids[range];
    let mut preview = "";
    let mut hovered = false;

    // Retain matching entities (including their focus), recycle only rows
    // outside the new window, and keep child order equal to tab order.
    let reorder = !rows.iter().map(|r| r.norad).eq(wanted.iter().copied());
    let mut old = if reorder {
        std::mem::take(rows)
    } else {
        Vec::new()
    };
    for (i, &norad) in wanted.iter().enumerate() {
        let Some(&entity) = index.map.get(&norad) else {
            continue;
        };
        let Ok((_, name, flags, model, error, tle)) = satellites.get(entity) else {
            continue;
        };
        let name = name.map_or("Unnamed", |n| n.0.as_str());
        let tracking = selected.tracking == Some(norad);
        let (status, color) = if error.is_some() {
            ("Error", Color::srgb(1.0, 0.2, 0.2))
        } else if model.is_some() {
            ("Ready", Color::srgb(0.2, 0.9, 0.2))
        } else if tle.is_some() {
            ("TLE", Color::srgb(0.9, 0.9, 0.2))
        } else {
            ("Fetching", Color::srgb(0.7, 0.7, 0.7))
        };
        let row = if reorder {
            let reusable = old.iter().position(|row| row.norad == norad).or_else(|| {
                old.iter().position(|row| {
                    wanted.binary_search(&row.norad).is_err()
                        && !row.focused(&widgets.focus)
                        && !row
                            .controls()
                            .iter()
                            .any(|id| widgets.pressed.contains(*id))
                })
            });
            if let Some(slot) = reusable {
                rows.push(old.swap_remove(slot));
                rows.last_mut().unwrap()
            } else {
                commands.entity(parent).with_children(|parent| {
                    rows.push(spawn_satellite_row(
                        parent, norad, name, flags, tracking, status, color,
                    ));
                });
                continue;
            }
        } else {
            &mut rows[i]
        };
        widgets.bind(&mut commands, row, norad, tracking);
        widgets.set_text(row.name_text, name);
        widgets.set_text(row.status_text, status);
        if let Ok((_, Some(mut current))) = widgets.texts.get_mut(row.status_text)
            && current.0 != color
        {
            current.0 = color;
        }
        for (id, enabled) in [
            (row.ground_track_chk, flags.show_ground_track),
            (row.trail_chk, flags.show_trail),
        ] {
            if widgets.checked.contains(id) != enabled {
                queue_set_checked(&mut commands, id, enabled);
            }
        }
        if widgets.cursors.get(row.root).is_ok_and(|c| c.cursor_over) {
            preview = name;
            hovered = true;
        } else if !hovered && row.focused(&widgets.focus) {
            preview = name;
        }
    }
    if reorder {
        for row in old {
            if row.focused(&widgets.focus) {
                widgets.focus.clear();
            }
            commands.entity(row.root).despawn();
        }
        let order: Vec<_> = rows.iter().map(|r| r.root).collect();
        commands.entity(parent).replace_children(&order);
    }
    *last_focus = widgets.focus.get();
    if let Ok(id) = widgets.preview.single() {
        widgets.set_text(id, preview);
    }
}

fn spawn_satellite_row(
    parent: &mut ChildSpawnerCommands,
    norad: u32,
    name: &str,
    flags: &SatelliteFlags,
    is_tracking: bool,
    status_text: &str,
    status_color: Color,
) -> Row {
    let mut remove_button = Entity::PLACEHOLDER;
    let mut track_btn = Entity::PLACEHOLDER;
    let mut name_text = Entity::PLACEHOLDER;
    let mut status_text_entity = Entity::PLACEHOLDER;
    let mut ground_track_chk = Entity::PLACEHOLDER;
    let mut trail_chk = Entity::PLACEHOLDER;

    let root = parent
        .spawn((
            RelativeCursorPosition::default(),
            Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(COLUMN_GAP),
                height: Val::Px(ROW_HEIGHT),
                padding: UiRect::bottom(Val::Px(2.0)),
                flex_shrink: 0.0,
                width: Val::Percent(100.0),
                ..default()
            },
            Pickable::IGNORE,
            ThemedText,
        ))
        .with_children(|row| {
            let label = track_label(norad, is_tracking);
            track_btn = spawn_feathers_button(
                row,
                ButtonVariant::selected(is_tracking),
                (
                    SatelliteActionButton {
                        norad,
                        action: SatelliteAction::Track,
                    },
                    AutoDirectionalNavigation::default(),
                ),
                (
                    bevy::ui::widget::Text::new(label),
                    ThemedText,
                    TextFont {
                        font_size: FontSize::Px(12.0),
                        ..default()
                    },
                ),
            );
            row.commands()
                .entity(track_btn)
                .insert(column_node(NORAD_WIDTH));

            name_text = spawn_name_cell(row, name);

            status_text_entity = row
                .spawn((
                    bevy::ui::widget::Text::new(status_text),
                    ThemedText,
                    TextColor(status_color),
                    status_node(),
                ))
                .id();

            // Ground Track Checkbox Container
            row.spawn(Node {
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..column_node(TOGGLE_WIDTH)
            })
            .with_children(|container| {
                let cb = spawn_feathers_checkbox(
                    container,
                    (
                        SatelliteToggle {
                            norad,
                            kind: SatelliteToggleKind::GroundTrack,
                        },
                        AutoDirectionalNavigation::default(),
                    ),
                    (bevy::ui::widget::Text::new(""), ThemedText),
                );
                if flags.show_ground_track {
                    container.commands().entity(cb).insert(Checked);
                }
                ground_track_chk = cb;
            });

            // Trail Checkbox Container
            row.spawn(Node {
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..column_node(TOGGLE_WIDTH)
            })
            .with_children(|container| {
                let cb = spawn_feathers_checkbox(
                    container,
                    (
                        SatelliteToggle {
                            norad,
                            kind: SatelliteToggleKind::Trail,
                        },
                        AutoDirectionalNavigation::default(),
                    ),
                    (bevy::ui::widget::Text::new(""), ThemedText),
                );
                if flags.show_trail {
                    container.commands().entity(cb).insert(Checked);
                }
                trail_chk = cb;
            });

            remove_button = spawn_feathers_button(
                row,
                ButtonVariant::Normal,
                (
                    SatelliteActionButton {
                        norad,
                        action: SatelliteAction::Remove,
                    },
                    AutoDirectionalNavigation::default(),
                ),
                (
                    bevy::ui::widget::Text::new("x"),
                    ThemedText,
                    TextFont {
                        font_size: FontSize::Px(12.0),
                        ..default()
                    },
                ),
            );
            row.commands()
                .entity(remove_button)
                .insert(column_node(REMOVE_WIDTH));
        })
        .id();
    Row {
        root,
        norad,
        track_btn,
        name_text,
        status_text: status_text_entity,
        ground_track_chk,
        trail_chk,
        remove_button,
        tracking: is_tracking,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list_app(count: u32) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            bevy::scene::ScenePlugin,
        ))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<UIState>()
        .init_resource::<UiLayoutState>()
        .init_resource::<InputFocus>()
        .init_resource::<SelectedSatellite>()
        .init_resource::<NoradIndex>()
        .init_resource::<RightPanelUI>()
        .init_resource::<SimulationTime>()
        .init_resource::<LaunchLibraryState>()
        .init_resource::<LaunchLibraryUiState>()
        .init_resource::<ArrowConfig>()
        .init_resource::<UiConfigBundle>()
        .init_resource::<HeatmapConfig>()
        .init_resource::<SpaceWeatherConfig>()
        .init_resource::<LaunchLibraryConfig>()
        .add_message::<CameraRequest>()
        .add_message::<MouseWheel>()
        .add_observer(handle_checkbox_change)
        .add_observer(handle_button_activate)
        .add_systems(
            Update,
            (scroll_right_panel_on_wheel, update_satellite_list).chain(),
        );
        let w = app.world_mut();
        w.commands()
            .spawn((Node::default(), SatellitesListSection))
            .with_children(|parent| {
                spawn_viewport(parent);
            });
        w.flush();
        let list = w
            .query_filtered::<Entity, With<SatelliteList>>()
            .single(w)
            .unwrap();
        w.entity_mut(list).insert(ComputedNode {
            size: Vec2::new(900.0, 480.0),
            inverse_scale_factor: 0.5,
            ..default()
        });
        add_group(w, 1..=count);
        (app, list)
    }

    fn add_group(w: &mut World, ids: std::ops::RangeInclusive<u32>) {
        for id in ids.rev() {
            let entity = w
                .spawn((
                    Satellite,
                    NoradId(id),
                    SatelliteName(format!("sat {id}")),
                    SatelliteFlags::default(),
                ))
                .id();
            w.resource_mut::<NoradIndex>().map.insert(id, entity);
        }
    }

    fn buttons(w: &mut World) -> Vec<(u32, Entity)> {
        let mut ids: Vec<_> = w
            .query::<(Entity, &SatelliteActionButton)>()
            .iter(w)
            .filter(|(_, a)| matches!(a.action, SatelliteAction::Track))
            .map(|(e, a)| (a.norad, e))
            .collect();
        ids.sort_unstable();
        ids
    }

    fn scroll(app: &mut App, list: Entity, offset: f32) {
        app.world_mut().get_mut::<ScrollPosition>(list).unwrap().0.y = offset;
        app.update();
    }

    #[test]
    fn recycled_long_names_are_clipped_separately_from_status() {
        let (mut app, list) = list_app(100);
        let w = app.world_mut();
        let satellite = w.resource::<NoradIndex>().map[&100];
        let long_name = "W".repeat(100);
        w.get_mut::<SatelliteName>(satellite).unwrap().0 = long_name.clone();
        w.resource_mut::<UIState>().show_right_panel = true;
        app.update();
        scroll(&mut app, list, f32::MAX);

        let w = app.world_mut();
        let (_, parent) = w
            .query::<(&Text, &ChildOf)>()
            .iter(w)
            .find(|(text, _)| text.0 == long_name)
            .unwrap();
        let cell = parent.parent();
        let node = w.get::<Node>(cell).unwrap();
        assert_eq!(node.overflow, Overflow::clip());
        assert_eq!(node.min_width, Val::Px(0.0));
        let row = w.get::<ChildOf>(cell).unwrap().parent();
        assert!(w.get::<Children>(row).unwrap().iter().any(|child| {
            w.get::<Text>(child)
                .is_some_and(|text| text.0 == "Fetching")
        }));
    }

    #[test]
    fn large_list_recycles_controls_and_preserves_the_satellite_state() {
        let (mut app, list) = list_app(11_160);
        app.update();
        assert!(buttons(app.world_mut()).is_empty());
        app.world_mut().resource_mut::<UIState>().show_right_panel = true;
        app.update();
        let first = buttons(app.world_mut());
        assert_eq!(first.len(), 11);
        assert_eq!(first[0].0, 1);
        scroll(&mut app, list, f32::MAX);
        let w = app.world_mut();
        let end = buttons(w);
        assert_eq!(end.len(), 11);
        let &(id, track) = end.last().unwrap();
        assert_eq!(id, 11_160);
        assert!(first.iter().any(|&(_, e)| e == track));
        w.trigger(Activate { entity: track });
        let toggles: Vec<_> = w
            .query::<(Entity, &SatelliteToggle)>()
            .iter(w)
            .filter_map(|(e, t)| (t.norad == id).then_some(e))
            .collect();
        assert_eq!(toggles.len(), 2);
        for source in toggles {
            w.trigger(ValueChange {
                source,
                value: true,
                is_final: true,
            });
        }
        scroll(&mut app, list, 3200.);
        assert!(buttons(app.world_mut()).len() <= 15);
        assert!(
            app.world_mut()
                .query_filtered::<&SatelliteToggle, With<Checked>>()
                .iter(app.world())
                .next()
                .is_none()
        );
        app.world_mut().resource_mut::<UIState>().show_right_panel = false;
        app.update();
        assert!(buttons(app.world_mut()).is_empty());
        app.world_mut().resource_mut::<UIState>().show_right_panel = true;
        scroll(&mut app, list, f32::MAX);
        let w = app.world_mut();
        assert_eq!(w.resource::<SelectedSatellite>().tracking, Some(id));
        let flags = w
            .get::<SatelliteFlags>(w.resource::<NoradIndex>().map[&id])
            .unwrap();
        assert!(flags.show_trail && flags.show_ground_track);
        let toggles: Vec<_> = w
            .query_filtered::<&SatelliteToggle, With<Checked>>()
            .iter(w)
            .map(|t| t.norad)
            .collect();
        assert_eq!(toggles, [id, id]);
        let remove = w
            .query::<(Entity, &SatelliteActionButton)>()
            .iter(w)
            .find(|(_, a)| a.norad == id && matches!(a.action, SatelliteAction::Remove))
            .unwrap()
            .0;
        w.resource_mut::<InputFocus>()
            .set(remove, FocusCause::Navigated);
        w.trigger(Activate { entity: remove });
        app.update();
        assert!(app.world().resource::<InputFocus>().get().is_none());
        assert_eq!(buttons(app.world_mut()).last().unwrap().0, id - 1);
        let clear = app.world_mut().spawn(ButtonAction::ClearAll).id();
        app.world_mut().trigger(Activate { entity: clear });
        app.update();
        assert!(buttons(app.world_mut()).is_empty());
        assert_eq!(app.world().get::<ScrollPosition>(list).unwrap().0.y, 0.);
    }

    #[test]
    fn bulk_checkboxes_only_accept_input_when_satellites_are_ready() {
        use bevy::ui_widgets::{Checkbox, CheckboxPlugin, ToggleChecked};

        let (mut app, _) = list_app(1);
        app.add_plugins(CheckboxPlugin)
            .init_resource::<CameraFocusState>()
            .add_observer(checkbox_self_update)
            .add_systems(Update, sync_widget_states);
        let controls = [CheckboxBinding::TrailsAll, CheckboxBinding::TracksAll]
            .map(|binding| app.world_mut().spawn((Checkbox, binding)).id());
        app.update();
        let world = app.world_mut();
        for entity in controls {
            assert!(world.get::<InteractionDisabled>(entity).is_some());
        }

        let satellite = world.resource::<NoradIndex>().map[&1];
        let elements = sgp4::Elements::from_tle(
            None,
            b"1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927",
            b"2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537",
        )
        .unwrap();
        world.entity_mut(satellite).insert(Propagator(
            sgp4::Constants::from_elements(&elements).unwrap(),
        ));
        app.update();
        for entity in controls {
            assert!(app.world().get::<InteractionDisabled>(entity).is_none());
            app.world_mut().trigger(ToggleChecked { entity });
        }
        app.update();
        let flags = app.world().get::<SatelliteFlags>(satellite).unwrap();
        assert!(flags.show_trail && flags.show_ground_track);

        let clear = app.world_mut().spawn(ButtonAction::ClearAll).id();
        app.world_mut().trigger(Activate { entity: clear });
        app.update();
        app.update();
        for entity in controls {
            assert!(app.world().get::<InteractionDisabled>(entity).is_some());
            assert!(app.world().get::<Checked>(entity).is_none());
            app.world_mut().trigger(ToggleChecked { entity });
        }
        app.update();
        for entity in controls {
            assert!(app.world().get::<Checked>(entity).is_none());
        }
    }

    #[test]
    fn adding_lower_ids_keeps_the_focused_satellite_on_screen() {
        let (mut app, list) = list_app(0);
        let w = app.world_mut();
        w.resource_mut::<UIState>().show_right_panel = true;
        let preview = w.spawn((Text::default(), NamePreview)).id();
        add_group(w, 100_001..=100_100);
        app.update();
        let (id, target) = buttons(app.world_mut())[3];
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(target, FocusCause::Navigated);
        app.update();
        add_group(app.world_mut(), 1..=100);
        app.update();
        let w = app.world_mut();
        assert_eq!(w.resource::<InputFocus>().get(), Some(target));
        assert!(buttons(w).contains(&(id, target)));
        assert_eq!(w.get::<Text>(preview).unwrap().0, "sat 100004");
        let offset = w.get::<ScrollPosition>(list).unwrap().0.y;
        let top = INSET + 103. * ROW_HEIGHT;
        assert!(offset <= top && top + ROW_HEIGHT <= offset + 240.);
    }

    #[test]
    fn navigation_reveals_buffered_rows_and_a_pressed_control_is_never_rebound() {
        let (mut app, list) = list_app(100);
        app.world_mut().resource_mut::<UIState>().show_right_panel = true;
        app.update();
        let (_, target) = buttons(app.world_mut())[10];
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(target, FocusCause::Navigated);
        app.update();
        assert_eq!(app.world().get::<ScrollPosition>(list).unwrap().0.y, 116.);
        assert_eq!(
            app.world()
                .get::<SatelliteActionButton>(target)
                .unwrap()
                .norad,
            11
        );
        app.world_mut().resource_mut::<InputFocus>().clear();
        app.world_mut().entity_mut(target).insert(Pressed);
        scroll(&mut app, list, 2000.);
        assert!(app.world().get_entity(target).is_err());
        let w = app.world_mut();
        w.get_mut::<ComputedNode>(list).unwrap().size.y = 240.;
        app.update();
        assert!(buttons(app.world_mut()).len() <= 11);
    }

    #[test]
    fn wheel_scrolls_inner_list_then_passes_remaining_distance_to_panel() {
        let (mut app, list) = list_app(100);
        let w = app.world_mut();
        w.resource_mut::<UIState>().show_right_panel = true;
        w.get_mut::<ComputedNode>(list).unwrap().content_size.y = 6416.;
        w.get_mut::<RelativeCursorPosition>(list)
            .unwrap()
            .cursor_over = true;
        let panel = w
            .spawn((
                RightPanelScroll,
                RelativeCursorPosition {
                    cursor_over: true,
                    ..default()
                },
                ScrollPosition::default(),
            ))
            .id();
        for (dy, inner, outer) in [(-40., 40., 0.), (-3000., 2968., 72.), (20., 2948., 72.)] {
            app.world_mut().write_message(MouseWheel {
                unit: MouseScrollUnit::Pixel,
                x: 0.,
                y: dy,
                window: Entity::PLACEHOLDER,
                phase: bevy::input::touch::TouchPhase::Moved,
            });
            app.update();
            assert_eq!(app.world().get::<ScrollPosition>(list).unwrap().0.y, inner);
            assert_eq!(app.world().get::<ScrollPosition>(panel).unwrap().0.y, outer);
        }
    }
}
