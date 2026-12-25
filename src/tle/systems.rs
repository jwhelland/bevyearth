//! TLE processing systems

use crate::satellite::components::{
    NoradId, PropagationError, Propagator, Satellite, SatelliteColor, SatelliteFlags,
    SatelliteGroupUrl, SatelliteName, TleComponent,
};
use crate::satellite::resources::{ColorHueCounter, GroupRegistry, NoradIndex};
use crate::tle::types::{FetchChannels, FetchResultMsg, TleData};
use crate::ui::state::RightPanelUI;
use bevy::prelude::*;

/// System to drain fetch results and build SGP4 propagators.
///
/// When a new satellite arrives, this system spawns a data-only entity
/// (no mesh/material). The `materialize_satellite_entities_system` adds
/// rendering components on the next frame.
pub fn process_fetch_results_system(
    mut norad_index: ResMut<NoradIndex>,
    mut color_hue: ResMut<ColorHueCounter>,
    mut right_ui: ResMut<RightPanelUI>,
    group_registry: Option<Res<GroupRegistry>>,
    fetch: Option<Res<FetchChannels>>,
    mut commands: Commands,
    // Queries for updating existing satellite entities
    mut sat_query: Query<(&mut SatelliteColor, Option<&mut SatelliteName>), With<Satellite>>,
) {
    let Some(fetch) = fetch else { return };
    let Ok(guard) = fetch.res_rx.lock() else {
        return;
    };
    while let Ok(msg) = guard.try_recv() {
        match msg {
            FetchResultMsg::Success {
                norad,
                elements,
                group,
                warning,
            } => {
                let name_val = elements
                    .object_name
                    .clone()
                    .or_else(|| Some(format!("NORAD {norad}")));
                let tle_data = TleData {
                    epoch_utc: elements.datetime.and_utc(),
                };
                if let Some(warning) = warning {
                    right_ui.error = Some(warning);
                }

                // Build SGP4 model
                let sgp4_result = sgp4::Constants::from_elements(&elements);

                if let Some(&entity) = norad_index.map.get(&norad) {
                    // ── Update existing entity ──
                    let mut ec = commands.entity(entity);
                    ec.insert(TleComponent(tle_data));
                    ec.remove::<PropagationError>();

                    if let Some(name) = &name_val {
                        ec.insert(SatelliteName(name.clone()));
                    }

                    match sgp4_result {
                        Ok(constants) => {
                            ec.insert(Propagator(constants));
                        }
                        Err(e) => {
                            ec.remove::<Propagator>();
                            eprintln!("[SGP4] norad={norad} error: {e}");
                            ec.insert(PropagationError);
                        }
                    }

                    // Sync color if this satellite just got assigned to a group
                    if let Some(group_url) = &group {
                        if let Some(registry) = &group_registry
                            && let Some(grp) = registry.groups.get(group_url)
                            && let Ok((mut color, _)) = sat_query.get_mut(entity)
                        {
                            color.0 = grp.color;
                        }
                        ec.insert(SatelliteGroupUrl(group_url.clone()));
                    }
                } else {
                    // ── Spawn new data-only entity ──
                    let (color, group_url) = resolve_color(&group, &group_registry, &mut color_hue);

                    let mut ec = commands.spawn((
                        Satellite,
                        NoradId(norad),
                        SatelliteColor(color),
                        SatelliteFlags::default(),
                        TleComponent(tle_data),
                    ));

                    if let Some(name) = &name_val {
                        ec.insert(SatelliteName(name.clone()));
                    }

                    match sgp4_result {
                        Ok(constants) => {
                            ec.insert(Propagator(constants));
                        }
                        Err(e) => {
                            eprintln!("[SGP4] norad={norad} error: {e}");
                            ec.insert(PropagationError);
                        }
                    }

                    if let Some(url) = &group_url {
                        ec.insert(SatelliteGroupUrl(url.clone()));
                    }

                    let entity = ec.id();
                    norad_index.map.insert(norad, entity);
                }
            }
            FetchResultMsg::Failure { norad, error } => {
                eprintln!("[TLE DISPATCH] received FAILURE for norad={norad}: {error}");
                right_ui.error = Some(format!("Satellite fetch failed: {error}"));
                if let Some(&entity) = norad_index.map.get(&norad) {
                    commands
                        .entity(entity)
                        .remove::<TleComponent>()
                        .remove::<Propagator>()
                        .insert(PropagationError);
                } else {
                    eprintln!("[TLE DISPATCH] failure for unknown norad={norad} (not in index)");
                }
            }
            FetchResultMsg::GroupDone {
                group,
                count,
                warning,
            } => {
                println!("[TLE DISPATCH] group={group} done, {count} satellites loaded");
                right_ui.group_loading = false;
                if let Some(warning) = warning {
                    right_ui.error = Some(warning);
                }
            }
            FetchResultMsg::GroupFailure { group, error } => {
                eprintln!("[TLE DISPATCH] group={group} failed: {error}");
                right_ui.group_loading = false;
                right_ui.error = Some(format!("Group fetch failed: {error}"));
            }
        }
    }
}

/// Determine color for a new satellite based on group registry or golden-angle hue.
fn resolve_color(
    group: &Option<String>,
    group_registry: &Option<Res<GroupRegistry>>,
    color_hue: &mut ColorHueCounter,
) -> (Color, Option<String>) {
    if let Some(group_url) = group {
        if let Some(registry) = group_registry
            && let Some(grp) = registry.groups.get(group_url)
        {
            return (grp.color, Some(group_url.clone()));
        }
        // Group URL provided but not found in registry — use golden angle
        let color = Color::hsl(color_hue.next_hue, 0.8, 0.5);
        color_hue.next_hue = (color_hue.next_hue + 137.5) % 360.0;
        (color, Some(group_url.clone()))
    } else {
        let color = Color::hsl(color_hue.next_hue, 0.8, 0.5);
        color_hue.next_hue = (color_hue.next_hue + 137.5) % 360.0;
        (color, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tle::parser::{parse_gp_csv, tests::CSV};
    use crate::tle::types::FetchCommand;
    use std::sync::{Arc, Mutex, mpsc};

    #[test]
    fn csv_group_result_reaches_bevy_entity_and_ui() {
        let (cmd_tx, _cmd_rx) = mpsc::channel::<FetchCommand>();
        let (res_tx, res_rx) = mpsc::channel::<FetchResultMsg>();
        let mut app = App::new();
        app.init_resource::<NoradIndex>()
            .init_resource::<ColorHueCounter>()
            .insert_resource(RightPanelUI {
                group_loading: true,
                ..default()
            })
            .insert_resource(FetchChannels {
                cmd_tx,
                res_rx: Arc::new(Mutex::new(res_rx)),
            })
            .add_systems(Update, process_fetch_results_system);
        let group = "https://celestrak.org/NORAD/elements/gp.php?GROUP=last-30-days&FORMAT=CSV";
        let elements = parse_gp_csv(CSV).unwrap().remove(1);
        let epoch = elements.datetime.and_utc();
        res_tx
            .send(FetchResultMsg::Success {
                norad: 101605,
                elements,
                group: Some(group.to_owned()),
                warning: None,
            })
            .unwrap();
        res_tx
            .send(FetchResultMsg::GroupDone {
                group: group.to_owned(),
                count: 1,
                warning: Some("Using last good snapshot".to_owned()),
            })
            .unwrap();
        app.update();
        let world = app.world();
        let entity = world.resource::<NoradIndex>().map[&101605];
        assert_eq!(world.get::<NoradId>(entity).unwrap().0, 101605);
        assert_eq!(
            world.get::<TleComponent>(entity).unwrap().0.epoch_utc,
            epoch
        );
        assert!(world.get::<Propagator>(entity).is_some());
        assert_eq!(world.get::<SatelliteGroupUrl>(entity).unwrap().0, group);
        assert!(!world.resource::<RightPanelUI>().group_loading);
        assert_eq!(
            world.resource::<RightPanelUI>().error.as_deref(),
            Some("Using last good snapshot")
        );
    }
}
