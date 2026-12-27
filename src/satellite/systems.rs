//! Satellite systems for propagation and position updates

use crate::camera::MainCamera;
use crate::core::space::{EARTH_RADIUS_KM_F64, WorldEcefKm, ecef_to_bevy_km};
use crate::orbital::{
    Dut1, SimulationTime, eci_to_ecef_km, gmst_rad_with_dut1, minutes_since_epoch,
};
use crate::satellite::components::{
    NoradId, OrbitTrail, PropagationError, Propagator, Satellite, SatelliteColor, SatelliteFlags,
    SatelliteGroupUrl, SatelliteName, TleComponent, TrailPoint,
};
use crate::satellite::resources::{
    GroupMaterialCache, GroupRegistry, SatelliteRenderAssets, SelectedSatellite, TrailStats,
};
use bevy::color::LinearRgba;
use bevy::math::DVec3;
use bevy::picking::events::PointerClick;
use bevy::prelude::*;
use chrono::Duration;

type PropagateQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<(&'static TleComponent, &'static Propagator)>,
        &'static mut Transform,
        &'static mut Visibility,
        Option<&'static mut WorldEcefKm>,
        Has<PropagationError>,
    ),
    With<Satellite>,
>;

type UnmaterializedQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static NoradId,
        &'static SatelliteColor,
        Option<&'static SatelliteGroupUrl>,
    ),
    (With<Satellite>, Without<Mesh3d>),
>;

type TrailQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static NoradId,
        &'static SatelliteFlags,
        &'static WorldEcefKm,
        Option<&'static mut OrbitTrail>,
    ),
    With<Satellite>,
>;

fn emissive_scale(intensity: f32) -> f32 {
    // Square for perceptual control: low values have more visible effect, high values still pop.
    intensity * intensity
}

/// Create shared satellite render assets
pub fn init_satellite_render_assets(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    let mesh = Sphere::new(1.0).mesh().ico(4).unwrap();
    commands.insert_resource(SatelliteRenderAssets {
        sphere_mesh: meshes.add(mesh),
    });
}

/// System to propagate satellites using SGP4 and update their transforms
pub fn propagate_satellites_system(
    sim_time: Res<SimulationTime>,
    dut1: Res<Dut1>,
    mut q: PropagateQuery<'_, '_>,
    mut commands: Commands,
) {
    let gmst = gmst_rad_with_dut1(sim_time.current_utc, **dut1);
    for (entity, model, mut transform, mut visibility, world, failed) in &mut q {
        let position = model.and_then(|(tle, propagator)| {
            let mins = minutes_since_epoch(sim_time.current_utc, tle.0.epoch_utc);
            let state = propagator.0.propagate(sgp4::MinutesSinceEpoch(mins)).ok()?;
            let ecef = eci_to_ecef_km(DVec3::from_array(state.position), gmst);
            // SGP4 can return a position inside Earth for a decayed orbit.
            (ecef.is_finite() && ecef.length_squared() > EARTH_RADIUS_KM_F64.powi(2))
                .then_some(ecef)
        });

        let Some(ecef) = position else {
            // Keep the model for retries, but never expose a stale position
            // to the camera, trails, ground tracks or visibility calculations.
            if world.is_some() {
                *visibility = Visibility::Hidden;
                commands
                    .entity(entity)
                    .remove::<(WorldEcefKm, OrbitTrail)>();
            }
            if model.is_some() && !failed {
                commands.entity(entity).insert(PropagationError);
            }
            continue;
        };

        transform.translation = ecef_to_bevy_km(ecef);
        if let Some(mut world) = world {
            world.0 = ecef;
        } else {
            *visibility = Visibility::Visible;
            commands.entity(entity).insert(WorldEcefKm(ecef));
        }
        if failed {
            commands.entity(entity).remove::<PropagationError>();
        }
    }
}

/// System to add rendering components (mesh, material, transform) to satellite
/// entities that don't have them yet. Entities are spawned as data-only by the
/// TLE processing system; this system "materializes" them for rendering.
pub fn materialize_satellite_entities_system(
    unmaterialized: UnmaterializedQuery<'_, '_>,
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
    render_assets: Res<SatelliteRenderAssets>,
    mut group_materials: ResMut<GroupMaterialCache>,
    config_bundle: Res<crate::ui::systems::UiConfigBundle>,
) {
    let sphere_radius = config_bundle.render_cfg.sphere_radius;
    let emissive_intensity = config_bundle.render_cfg.emissive_intensity;

    for (entity, norad_id, color, group_url_opt) in unmaterialized.iter() {
        let material_handle = if let Some(group_url) = group_url_opt {
            // Reuse or create shared group material
            if let Some(handle) = group_materials.materials.get(&group_url.0) {
                handle.clone()
            } else {
                let handle = materials.add(StandardMaterial {
                    base_color: color.0,
                    emissive: LinearRgba::from(color.0) * emissive_scale(emissive_intensity),
                    ..Default::default()
                });
                group_materials
                    .materials
                    .insert(group_url.0.clone(), handle.clone());
                handle
            }
        } else {
            // Individual material
            materials.add(StandardMaterial {
                base_color: color.0,
                emissive: LinearRgba::from(color.0) * emissive_scale(emissive_intensity),
                ..Default::default()
            })
        };

        commands.entity(entity).insert((
            Mesh3d(render_assets.sphere_mesh.clone()),
            MeshMaterial3d(material_handle),
            Transform::from_scale(Vec3::splat(sphere_radius)),
            Visibility::Hidden,
            Name::new(format!("Satellite {}", norad_id.0)),
        ));
    }
}

// About 20 MiB of point storage. Limit the drawing work separately.
const TRAIL_POINT_BUDGET: usize = 512_000;
const TRAIL_SEGMENT_BUDGET: usize = 160_000;

fn trail_weight(camera: Option<Vec3>, position: DVec3) -> usize {
    // Favor satellites closer to the camera than Earth's center. This changes
    // render detail only, so moving the camera never reshapes stored history.
    if camera
        .is_some_and(|eye| eye.distance_squared(ecef_to_bevy_km(position)) < eye.length_squared())
    {
        2
    } else {
        1
    }
}

/// Sample at the requested cadence. When memory is constrained, progressively
/// replace the newest sample until it is far enough from its predecessor to
/// retain. This keeps the head current and preserves the usual time span.
fn sample_trail(
    trail: &mut OrbitTrail,
    point: TrailPoint,
    limit: usize,
    interval: Duration,
    spacing: Duration,
    max_gap: Duration,
) {
    let history = &mut trail.history;
    if let Some(last) = history.back() {
        let elapsed = point.timestamp - last.timestamp;
        // Break the line on rewind or a large forward jump (e.g. sleep).
        if elapsed < Duration::zero() || elapsed > max_gap {
            history.clear();
        }
    }

    if history.len() > limit {
        // A former tracking target may contain hours of dense history. Keep
        // only the span a trail at the new spacing could have collected.
        let span = spacing * (limit - 1) as i32;
        while history
            .front()
            .is_some_and(|p| point.timestamp - p.timestamp > span)
        {
            history.pop_front();
        }
        if history.len() > limit {
            let last = history.len() - 1;
            *history = (0..limit)
                .map(|i| history[i * last / (limit - 1)])
                .collect();
        }
    }
    if history.capacity() > limit {
        history.shrink_to(limit);
    }
    if let Some(last) = history.back() {
        if point.timestamp - last.timestamp < interval {
            return;
        }
        if history.len() >= 2 && last.timestamp - history[history.len() - 2].timestamp < spacing {
            history.pop_back();
        }
    }
    if history.len() == limit {
        history.pop_front();
    }
    if history.len() == history.capacity() {
        history.reserve_exact(limit - history.len());
    }
    history.push_back(point);
}

pub fn update_orbit_trails_system(
    (sim_time, real_time): (Res<SimulationTime>, Res<Time<Real>>),
    config_bundle: Res<crate::ui::systems::UiConfigBundle>,
    selected: Res<SelectedSatellite>,
    cameras: Query<&Transform, With<MainCamera>>,
    mut trails: TrailQuery<'_, '_>,
    mut stats: ResMut<TrailStats>,
    mut commands: Commands,
) {
    let camera = cameras.single().ok().map(|t| t.translation);
    let mut count = 0;
    let mut weight = 0;
    let mut tracked = false;
    for (_, id, flags, pos, _) in &trails {
        if flags.show_trail {
            if selected.tracking == Some(id.0) {
                tracked = true;
            } else {
                count += 1;
                weight += trail_weight(camera, pos.0);
            }
        }
    }

    // Reserve full detail for the tracked satellite. Share the remainder
    // evenly for storage and by distance for drawing.
    let config = &config_bundle.trail_cfg;
    let requested = config.max_points.clamp(2, TRAIL_SEGMENT_BUDGET + 1);
    let points_left = TRAIL_POINT_BUDGET - usize::from(tracked) * requested;
    let lines_left = TRAIL_SEGMENT_BUDGET - usize::from(tracked) * (requested - 1);
    let shared = requested.min((points_left / count.max(1)).max(2));
    let interval = Duration::milliseconds((config.update_interval_seconds * 1000.).round() as i64);
    // At 1,000x a normal 125 ms frame covers more than two simulated minutes.
    // Allow one scaled frame plus any unsampled time, except after a stall.
    let mut max_gap = Duration::minutes(2);
    if real_time.delta() < std::time::Duration::from_secs(1) {
        max_gap = max_gap.max(sim_time.scaled_duration(real_time.delta()) + interval);
    }
    // For long histories avoid approximating an entire orbit with a few chords.
    let spacing =
        (interval * (requested - 1) as i32 / (shared - 1) as i32).min(Duration::minutes(1));
    let mut totals = TrailStats::default();
    let mut remaining = lines_left;
    for (entity, id, flags, pos, mut trail) in &mut trails {
        let priority = selected.tracking == Some(id.0);
        if !flags.show_trail || (!priority && remaining == 0) {
            totals.reduced |= flags.show_trail;
            if trail.is_some() {
                commands.entity(entity).remove::<OrbitTrail>();
            }
            continue;
        }

        let (limit, spacing, draw_limit) = if priority {
            (requested, interval, requested - 1)
        } else {
            // Guarantee one segment per trail while possible. Integer division
            // rounds down, keeping the sum within budget without a sort.
            let lines = if count * (shared - 1) <= lines_left {
                shared - 1
            } else {
                1 + lines_left.saturating_sub(count) * trail_weight(camera, pos.0) / weight
            };
            remaining -= lines;
            (shared, spacing, lines)
        };

        let mut new_trail = OrbitTrail::default();
        let buffer = trail.as_deref_mut().unwrap_or(&mut new_trail);
        let point = TrailPoint {
            position_ecef_km: pos.0,
            timestamp: sim_time.current_utc,
        };
        sample_trail(buffer, point, limit, interval, spacing, max_gap);
        let available = buffer.history.len() - 1;
        buffer.draw_segments = available.min(draw_limit);
        totals.points += buffer.history.len();
        totals.segments += buffer.draw_segments;
        totals.reduced |= limit < config.max_points || available > draw_limit;
        if trail.is_none() {
            commands.entity(entity).insert(new_trail);
        }
    }
    stats.set_if_neq(totals);
}

pub fn draw_orbit_trails_system(
    trails: Query<(&OrbitTrail, &SatelliteColor), With<Satellite>>,
    mut gizmos: Gizmos,
) {
    for (trail, color) in &trails {
        if trail.draw_segments == 0 {
            continue;
        }

        // A strip shares adjacent endpoints. Convert color only once per orbit.
        let linear = LinearRgba::from(color.0);
        gizmos.linestrip_gradient((0..=trail.draw_segments).map(|step| {
            // Include both endpoints even when the stride isn't integral.
            let index = step * (trail.history.len() - 1) / trail.draw_segments;
            let position = ecef_to_bevy_km(trail.history[index].position_ecef_km);
            let alpha = 0.1 + 0.9 * step as f32 / trail.draw_segments as f32;
            (position, linear.with_alpha(alpha))
        }));
    }
}

/// System to handle satellite click events and update the clicked satellite in the store
pub fn satellite_click_system(
    mut click_events: MessageReader<PointerClick>,
    norad_query: Query<(&NoradId, Option<&SatelliteName>), With<Satellite>>,
    mut all_satellites: Query<&mut SatelliteFlags, With<Satellite>>,
) {
    for event in click_events.read() {
        let clicked_entity = event.entity;

        // Check if the clicked entity is a satellite
        if let Ok((norad, name_opt)) = norad_query.get(clicked_entity) {
            // First, clear the clicked status from all satellites
            for mut flags in &mut all_satellites {
                flags.is_clicked = false;
            }

            // Set clicked status on the clicked satellite
            if let Ok(mut flags) = all_satellites.get_mut(clicked_entity) {
                flags.is_clicked = true;

                info!(
                    "Clicked satellite: {} (NORAD: {})",
                    name_opt.map_or("Unnamed", |n| n.0.as_str()),
                    norad.0
                );
            }
        }
    }
}

/// System to update satellite rendering properties when config changes
pub fn update_satellite_rendering_system(
    config_bundle: Res<crate::ui::systems::UiConfigBundle>,
    mut satellite_query: Query<(&mut Transform, &SatelliteColor, Entity), With<Satellite>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    material_query: Query<&MeshMaterial3d<StandardMaterial>>,
    group_materials: Res<GroupMaterialCache>,
) {
    // Only update if the config has changed
    if !config_bundle.is_changed() {
        return;
    }

    for handle in group_materials.materials.values() {
        if let Some(mut material) = materials.get_mut(handle) {
            material.emissive = LinearRgba::from(material.base_color)
                * emissive_scale(config_bundle.render_cfg.emissive_intensity);
        }
    }

    for (mut transform, satellite_color, entity) in &mut satellite_query {
        // Update scale based on sphere_radius
        transform.scale = Vec3::splat(config_bundle.render_cfg.sphere_radius);

        // Update material emissive intensity and base color
        if let Ok(material_handle) = material_query.get(entity)
            && let Some(mut material) = materials.get_mut(&material_handle.0)
        {
            material.base_color = satellite_color.0;
            material.emissive = LinearRgba::from(satellite_color.0)
                * emissive_scale(config_bundle.render_cfg.emissive_intensity);
        }
    }
}

/// System to propagate group color changes to all satellites in affected groups
///
/// This system runs when the `GroupRegistry` is changed (e.g., via UI color picker)
/// and updates the color of all satellites belonging to the modified group.
pub fn update_group_colors_system(
    group_registry: Option<Res<GroupRegistry>>,
    config_bundle: Res<crate::ui::systems::UiConfigBundle>,
    mut satellite_query: Query<(&mut SatelliteColor, &SatelliteGroupUrl, Entity), With<Satellite>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    material_query: Query<&MeshMaterial3d<StandardMaterial>>,
    group_materials: Res<GroupMaterialCache>,
) {
    // Only proceed if GroupRegistry exists and has changed
    let Some(registry) = group_registry else {
        return;
    };
    if !registry.is_changed() {
        return;
    }

    // Update cached group materials first (if any exist).
    for (group_url, group) in &registry.groups {
        if let Some(handle) = group_materials.materials.get(group_url)
            && let Some(mut material) = materials.get_mut(handle)
        {
            material.base_color = group.color;
            material.emissive = LinearRgba::from(group.color)
                * emissive_scale(config_bundle.render_cfg.emissive_intensity);
        }
    }

    // Update colors for satellites that belong to groups
    for (mut satellite_color, group_url, entity) in &mut satellite_query {
        if let Some(group) = registry.groups.get(&group_url.0) {
            satellite_color.0 = group.color;

            // Update the material for non-group-cached satellites
            if !group_materials.materials.contains_key(&group_url.0)
                && let Ok(material_handle) = material_query.get(entity)
                && let Some(mut material) = materials.get_mut(&material_handle.0)
            {
                material.base_color = group.color;
                material.emissive = LinearRgba::from(group.color)
                    * emissive_scale(config_bundle.render_cfg.emissive_intensity);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tle::TleData;
    use crate::ui::UiConfigBundle;

    #[test]
    fn compressed_history_keeps_both_ends_and_breaks_on_large_time_jumps() {
        let point = |second| TrailPoint {
            timestamp: chrono::DateTime::UNIX_EPOCH + Duration::seconds(second),
            position_ecef_km: DVec3::X * second as f64,
        };
        let mut trail = OrbitTrail::default();
        let interval = Duration::seconds(1);
        let max_gap = Duration::minutes(2);
        for second in 0..=31 {
            sample_trail(
                &mut trail,
                point(second),
                5,
                interval,
                Duration::seconds(5),
                max_gap,
            );
        }
        // Four intervals plus a moving head keep the visible span close to
        // twenty seconds even after the ring has wrapped around.
        assert_eq!(trail.history.len(), 5);
        assert_eq!(trail.history[0].timestamp, point(15).timestamp);
        assert_eq!(trail.history[4].timestamp, point(31).timestamp);
        sample_trail(
            &mut trail,
            point(31),
            3,
            interval,
            Duration::seconds(10),
            max_gap,
        );
        assert_eq!(trail.history.len(), 3);
        assert_eq!(trail.history[0].timestamp, point(15).timestamp);
        assert_eq!(trail.history[2].timestamp, point(31).timestamp);
        assert!(trail.history.capacity() <= 3);
        sample_trail(
            &mut trail,
            point(3600),
            3,
            interval,
            Duration::seconds(10),
            max_gap,
        );
        assert_eq!(trail.history.len(), 1);
        assert_eq!(trail.history[0].timestamp, point(3600).timestamp);
    }

    #[test]
    fn accelerated_frames_keep_trails_but_stalls_and_clock_jumps_break_them() {
        use bevy::time::{TimePlugin, TimeUpdateStrategy};
        use std::time::Duration as RealDuration;

        let mut app = App::new();
        let frame = RealDuration::from_millis(125);
        app.add_plugins((TimePlugin, crate::orbital::OrbitalPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
            .insert_resource(SimulationTime {
                current_utc: chrono::DateTime::UNIX_EPOCH,
                time_scale: 1000.0,
            })
            .init_resource::<UiConfigBundle>()
            .init_resource::<TrailStats>()
            .init_resource::<SelectedSatellite>()
            .add_systems(Update, update_orbit_trails_system);
        app.world_mut().resource_mut::<SelectedSatellite>().tracking = Some(1);
        app.world_mut().spawn((
            Satellite,
            NoradId(1),
            SatelliteFlags {
                show_trail: true,
                ..default()
            },
            WorldEcefKm(DVec3::X * 6800.),
        ));
        app.update();
        app.update();
        app.update();
        assert_eq!(app.world().resource::<TrailStats>().segments, 2);

        app.world_mut().resource_mut::<SimulationTime>().current_utc += Duration::hours(1);
        app.update();
        assert_eq!(app.world().resource::<TrailStats>().segments, 0);
        app.update();
        assert_eq!(app.world().resource::<TrailStats>().segments, 1);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(RealDuration::from_secs(
            5,
        )));
        app.update();
        assert_eq!(app.world().resource::<TrailStats>().segments, 0);
    }

    #[test]
    fn all_trails_respects_budgets_prioritizes_tracking_and_frees_disabled_buffers() {
        let mut app = App::new();
        app.init_resource::<SimulationTime>()
            .init_resource::<Time<Real>>()
            .init_resource::<UiConfigBundle>()
            .init_resource::<TrailStats>()
            .init_resource::<SelectedSatellite>()
            .add_systems(Update, update_orbit_trails_system);
        let world = app.world_mut();
        world.resource_mut::<UiConfigBundle>().trail_cfg.max_points = 10_000;
        world.resource_mut::<SelectedSatellite>().tracking = Some(1);
        world.spawn((MainCamera, Transform::from_xyz(0.0, 0.0, 25_000.0)));
        let ids: Vec<_> = (1..=11_160)
            .map(|id| {
                let distance = if id % 2 == 0 { 6800.0 } else { -6800.0 };
                world
                    .spawn((
                        Satellite,
                        NoradId(id),
                        SatelliteFlags {
                            show_trail: true,
                            ..default()
                        },
                        WorldEcefKm(DVec3::X * distance),
                    ))
                    .id()
            })
            .collect();
        for _ in 0..60 {
            app.world_mut().resource_mut::<SimulationTime>().current_utc += Duration::minutes(1);
            app.update();
        }

        let world = app.world_mut();
        let tracked = world.get::<OrbitTrail>(ids[0]).unwrap();
        let near = world.get::<OrbitTrail>(ids[1]).unwrap();
        let far = world.get::<OrbitTrail>(ids[2]).unwrap();
        assert_eq!(tracked.history.len(), 60);
        assert_eq!(tracked.draw_segments, 59);
        assert!(tracked.history.len() > near.history.len());
        assert!(near.draw_segments > far.draw_segments);
        assert!(far.draw_segments > 0);
        let mut capacity = 0;
        let mut segments = 0;
        for trail in world.query::<&OrbitTrail>().iter(world) {
            capacity += trail.history.capacity();
            segments += trail.draw_segments;
        }
        let stats = world.resource::<TrailStats>();
        assert!(stats.reduced);
        assert_eq!(stats.segments, segments);
        assert!(stats.points <= capacity);
        assert!(capacity <= TRAIL_POINT_BUDGET);
        assert!(segments <= TRAIL_SEGMENT_BUDGET);

        // Switch away from a full 10,000-point history. The former target
        // should cover only the most recent minute per remaining interval.
        let now = world.resource::<SimulationTime>().current_utc;
        world.get_mut::<OrbitTrail>(ids[0]).unwrap().history = (0..10_000)
            .rev()
            .map(|i| TrailPoint {
                timestamp: now - Duration::seconds(2 * i),
                position_ecef_km: DVec3::X * 6800.,
            })
            .collect();
        world.resource_mut::<SelectedSatellite>().tracking = Some(2);
        app.update();
        let world = app.world_mut();
        let history = &world.get::<OrbitTrail>(ids[0]).unwrap().history;
        assert_eq!(history.len(), (TRAIL_POINT_BUDGET - 10_000) / 11_159);
        for (i, point) in history.iter().rev().enumerate() {
            assert_eq!(point.timestamp, now - Duration::minutes(i as i64));
        }

        for mut flags in world.query::<&mut SatelliteFlags>().iter_mut(world) {
            flags.show_trail = false;
        }
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&OrbitTrail>().iter(world).count(), 0);
        assert!(!world.resource::<TrailStats>().reduced);
    }

    #[test]
    fn rewind_restarts_trail_at_the_current_position() {
        let mut app = App::new();
        app.init_resource::<SimulationTime>()
            .init_resource::<Time<Real>>()
            .init_resource::<UiConfigBundle>()
            .init_resource::<TrailStats>()
            .init_resource::<SelectedSatellite>()
            .add_systems(Update, update_orbit_trails_system);
        let now = app.world().resource::<SimulationTime>().current_utc;
        let position = DVec3::X * 6800.0;
        let id = app
            .world_mut()
            .spawn((
                Satellite,
                NoradId(1),
                SatelliteFlags {
                    show_trail: true,
                    ..default()
                },
                WorldEcefKm(position),
                OrbitTrail {
                    history: [TrailPoint {
                        position_ecef_km: DVec3::Y * 6800.0,
                        timestamp: now + Duration::hours(3),
                    }]
                    .into(),
                    ..default()
                },
            ))
            .id();

        app.update();
        let history = &app.world().get::<OrbitTrail>(id).unwrap().history;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].timestamp, now);
        assert_eq!(history[0].position_ecef_km, position);

        for (seconds, expected) in [(1, 1), (2, 2)] {
            app.world_mut().resource_mut::<SimulationTime>().current_utc =
                now + Duration::seconds(seconds);
            app.update();
            assert_eq!(
                app.world().get::<OrbitTrail>(id).unwrap().history.len(),
                expected
            );
        }
    }

    #[test]
    fn failed_prediction_invalidates_position_and_recovers_on_rewind() {
        // SGP4 verification case 33333 fails 25 minutes after epoch.
        let elements = sgp4::Elements::from_tle(
            None,
            b"1 33333U 05037B   05333.02012661  .25992681  00000-0  24476-3 0  1532",
            b"2 33333  96.4736 157.9986 9950000 244.0492 110.6523  4.00004038 10700",
        )
        .unwrap();
        let epoch = elements.datetime.and_utc();
        let model = sgp4::Constants::from_elements(&elements).unwrap();
        assert!(model.propagate(sgp4::MinutesSinceEpoch(25.0)).is_err());

        let mut app = App::new();
        app.init_resource::<Dut1>()
            .init_resource::<Time<Real>>()
            .init_resource::<UiConfigBundle>()
            .init_resource::<TrailStats>()
            .init_resource::<SelectedSatellite>()
            .init_resource::<GroupMaterialCache>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .insert_resource(SimulationTime {
                current_utc: epoch,
                time_scale: 1.0,
            })
            .add_systems(Startup, init_satellite_render_assets)
            .add_systems(
                Update,
                (
                    materialize_satellite_entities_system,
                    propagate_satellites_system,
                    update_orbit_trails_system,
                )
                    .chain(),
            );
        let id = app
            .world_mut()
            .spawn((
                Satellite,
                NoradId(33333),
                SatelliteColor(Color::WHITE),
                SatelliteFlags {
                    show_trail: true,
                    ..default()
                },
            ))
            .id();
        app.update();
        assert_eq!(app.world().get::<Visibility>(id), Some(&Visibility::Hidden));
        assert!(app.world().get::<PropagationError>(id).is_none());

        app.world_mut().entity_mut(id).insert((
            TleComponent(TleData { epoch_utc: epoch }),
            Propagator(model),
        ));
        app.update();
        let original = app.world().get::<WorldEcefKm>(id).unwrap().0;
        assert_eq!(
            app.world().get::<Visibility>(id),
            Some(&Visibility::Visible)
        );
        assert!(app.world().get::<OrbitTrail>(id).is_some());

        app.world_mut().resource_mut::<SimulationTime>().current_utc =
            epoch + Duration::minutes(25);
        app.update();
        let failed = app.world().entity(id);
        assert!(failed.contains::<PropagationError>());
        assert!(failed.contains::<Propagator>());
        assert!(!failed.contains::<WorldEcefKm>());
        assert!(!failed.contains::<OrbitTrail>());
        assert_eq!(failed.get::<Visibility>(), Some(&Visibility::Hidden));

        app.world_mut().resource_mut::<SimulationTime>().current_utc = epoch;
        app.update();
        let recovered = app.world().entity(id);
        assert!(!recovered.contains::<PropagationError>());
        assert_eq!(recovered.get::<Visibility>(), Some(&Visibility::Visible));
        assert_eq!(recovered.get::<WorldEcefKm>().unwrap().0, original);
        assert_eq!(
            recovered.get::<Transform>().unwrap().translation,
            ecef_to_bevy_km(original)
        );
    }
}
