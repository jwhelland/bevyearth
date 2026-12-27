//! Satellite visibility heatmap implementation
//!
//! This module provides real-time satellite visibility heatmapping on the Earth surface.
//! It colors Earth mesh vertices based on the number of visible satellites from each point,
//! publishing complete snapshots computed in bounded background tasks.

use bevy::math::DVec3;
use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use chrono::{DateTime, Utc};
use std::sync::Arc;
use std::time::Instant;

use crate::core::coordinates::{hemisphere_prefilter_ecef_dvec, los_visible_ecef_dvec};
use crate::core::space::{EARTH_RADIUS_KM_F64, WorldEcefKm, bevy_to_ecef_km};
use crate::orbital::SimulationTime;
use crate::satellite::{Satellite, components::Propagator, propagate_satellites_system};
use crate::visualization::colormaps::turbo_colormap;
use crate::visualization::earth::EarthMeshHandle;

/// Component to mark the heatmap overlay entity
#[derive(Component)]
struct HeatmapOverlay;

/// Configuration resource for heatmap behavior
#[derive(Resource, Clone, Debug)]
pub struct HeatmapConfig {
    /// Enable/disable heatmap rendering
    pub enabled: bool,
    /// Update period in seconds (0.5 recommended for smooth updates)
    pub update_period_s: f32,
    /// Alpha transparency for heatmap colors (0.0-1.0)
    pub color_alpha: f32,
    /// Range normalization mode
    pub range_mode: RangeMode,
    /// Fixed maximum count for normalization (used when `range_mode` is Fixed)
    pub fixed_max: Option<u32>,
    /// Base vertices per task. Small groups can cover more vertices at the same cost.
    pub chunk_size: usize,
    /// Performance tuning: maximum new tasks per frame
    pub chunks_per_frame: usize,
}

/// Range normalization modes for color mapping
#[derive(Clone, Debug, PartialEq)]
pub enum RangeMode {
    /// Auto-scale based on current min/max values
    Auto,
    /// Use fixed maximum value
    Fixed,
}

impl Default for HeatmapConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            update_period_s: 0.5,
            color_alpha: 0.7,
            range_mode: RangeMode::Auto,
            fixed_max: Some(20),
            chunk_size: 2000,
            chunks_per_frame: 3,
        }
    }
}

/// Only completed snapshots can reach the render mesh.
#[derive(Resource, Default)]
pub struct HeatmapState {
    surface: Arc<[DVec3]>,
    pub vertex_counts: Vec<u32>,
    pub published_utc: Option<DateTime<Utc>>,
    pending: Option<Snapshot>,
    last_started: Option<Instant>,
    last_utc: Option<DateTime<Utc>>,
    satellite_count: usize,
}

struct Snapshot {
    utc: DateTime<Utc>,
    satellites: Arc<[DVec3]>,
    counts: Vec<u32>,
    next_vertex: usize,
    tasks: Vec<(usize, Task<Vec<u32>>)>,
}

impl HeatmapConfig {
    fn vertices_per_task(&self, satellite_count: usize) -> usize {
        // Avoid spreading inexpensive work (e.g. the ISS alone) over many
        // frames. A default task can handle at least 128k visibility tests.
        let base = self.chunk_size.max(1);
        base.max(base.saturating_mul(64) / satellite_count.max(1))
    }
}

impl Snapshot {
    fn new(utc: DateTime<Utc>, satellites: Arc<[DVec3]>, vertex_count: usize) -> Self {
        Self {
            utc,
            satellites,
            counts: vec![0; vertex_count],
            next_vertex: 0,
            tasks: Vec::new(),
        }
    }

    /// Only poll ready results. Workers own immutable inputs and private
    /// output ranges, so dropping this snapshot also discards any late work.
    fn advance(&mut self, surface: &Arc<[DVec3]>, config: &HeatmapConfig) -> bool {
        self.tasks.retain_mut(|(start, task)| {
            if let Some(chunk) = check_ready(task) {
                self.counts[*start..*start + chunk.len()].copy_from_slice(&chunk);
                false
            } else {
                true
            }
        });

        let pool = AsyncComputeTaskPool::get();
        let limit = pool.thread_num().clamp(1, 4);
        let chunk_size = config.vertices_per_task(self.satellites.len());
        for _ in 0..config.chunks_per_frame.max(1) {
            if self.next_vertex == surface.len() || self.tasks.len() >= limit {
                break;
            }
            let start = self.next_vertex;
            let end = start.saturating_add(chunk_size).min(surface.len());
            let vertices = Arc::clone(surface);
            let satellites = Arc::clone(&self.satellites);
            let task = pool.spawn(async move { count_chunk(&vertices[start..end], &satellites) });
            self.tasks.push((start, task));
            self.next_vertex = end;
        }
        self.next_vertex == surface.len() && self.tasks.is_empty()
    }
}

/// Nearby mesh vertices share a conservative horizon test. The corner of
/// their bounding box furthest along a satellite's direction maximizes the
/// dot product. If that corner fails, every vertex in the block fails.
/// Keep the original double-precision tests for all remaining candidates.
fn count_chunk(surface: &[DVec3], satellites: &[DVec3]) -> Vec<u32> {
    const BLOCK: usize = 24;
    let mut counts = Vec::with_capacity(surface.len());
    let mut candidates = Vec::new();
    for block in surface.chunks(BLOCK) {
        let subset = if satellites.len() <= BLOCK {
            satellites
        } else {
            let (min, max) = block
                .iter()
                .fold((block[0], block[0]), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            candidates.clear();
            candidates.extend(satellites.iter().copied().filter(|&sat| {
                let corner = DVec3::select(sat.cmpge(DVec3::ZERO), max, min);
                hemisphere_prefilter_ecef_dvec(corner, sat, EARTH_RADIUS_KM_F64)
            }));
            &candidates
        };
        counts.extend(
            block
                .iter()
                .map(|point| count_visible_satellites(point, subset, EARTH_RADIUS_KM_F64)),
        );
    }
    counts
}

pub struct HeatmapPlugin;

impl Plugin for HeatmapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HeatmapConfig>()
            .init_resource::<HeatmapState>()
            .add_systems(
                Update,
                (
                    initialize_heatmap_system,
                    update_heatmap_system.after(propagate_satellites_system),
                )
                    .chain(),
            );
    }
}

fn initialize_heatmap_system(
    earth_mesh: Option<Res<EarthMeshHandle>>,
    mut state: ResMut<HeatmapState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if !state.surface.is_empty() {
        return;
    }
    let Some(earth) = earth_mesh.and_then(|source| meshes.get(&source.handle)) else {
        return;
    };
    let Some(VertexAttributeValues::Float32x3(vertices)) =
        earth.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return;
    };
    if vertices.is_empty() {
        return;
    }

    state.surface = vertices
        .iter()
        .map(|&pos| surface_point_ecef_km(Vec3::from(pos)))
        .collect();
    let mut overlay = earth.clone();
    overlay.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0; 4]; vertices.len()]);
    let material = StandardMaterial {
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    };
    commands.spawn((
        Mesh3d(meshes.add(overlay)),
        MeshMaterial3d(materials.add(material)),
        Transform::from_scale(Vec3::splat(1.001)),
        Visibility::Hidden,
        HeatmapOverlay,
    ));
}

type NewInputs<'w, 's> = Query<
    'w,
    's,
    (),
    (
        With<Satellite>,
        Or<(Added<WorldEcefKm>, Changed<Propagator>)>,
    ),
>;

fn update_heatmap_system(
    config: Res<HeatmapConfig>,
    mut state: ResMut<HeatmapState>,
    clock: Res<SimulationTime>,
    satellites: Query<&WorldEcefKm, With<Satellite>>,
    new_inputs: NewInputs<'_, '_>,
    mut overlay: Query<(&Mesh3d, &mut Visibility), With<HeatmapOverlay>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Ok((mesh, mut visibility)) = overlay.single_mut() else {
        return;
    };
    let count = if config.enabled {
        satellites.iter().len()
    } else {
        0
    };
    let state = &mut *state;
    let rewound = state
        .last_utc
        .replace(clock.current_utc)
        .is_some_and(|t| t > clock.current_utc);
    // Count changes catch removals and failures. Added positions also catch
    // equal-size replacements and recovery in the same frame as a removal.
    if count != state.satellite_count || rewound || (count > 0 && !new_inputs.is_empty()) {
        state.pending = None;
        state.published_utc = None;
        state.vertex_counts.clear();
        state.last_started = None;
        state.satellite_count = count;
        *visibility = Visibility::Hidden;
    }
    if count == 0 {
        return;
    }

    if state.pending.is_none()
        && state
            .last_started
            .is_none_or(|start| start.elapsed().as_secs_f32() >= config.update_period_s)
    {
        let snapshot = satellites.iter().map(|p| p.0).collect();
        state.pending = Some(Snapshot::new(
            clock.current_utc,
            snapshot,
            state.surface.len(),
        ));
        state.last_started = Some(Instant::now());
    }

    let mut ready = false;
    if let Some(mut job) = state.pending.take() {
        if job.advance(&state.surface, &config) {
            state.published_utc = Some(job.utc);
            state.vertex_counts = job.counts;
            ready = true;
        } else {
            state.pending = Some(job);
        }
    }

    // No mutable mesh access between publications. A mutable borrow alone
    // can mark the entire overlay for upload to the render world.
    if (ready || config.is_changed())
        && !state.vertex_counts.is_empty()
        && let Some(mut mesh) = meshes.get_mut(&mesh.0)
    {
        apply_colors_to_mesh(&mut mesh, &state.vertex_counts, &config);
        visibility.set_if_neq(Visibility::Visible);
    }
}

// Normalize after widening. A point rounded below the surface in f32
// makes even an unobstructed ray appear to intersect Earth near its origin.
fn surface_point_ecef_km(vertex: Vec3) -> DVec3 {
    bevy_to_ecef_km(vertex).normalize() * EARTH_RADIUS_KM_F64
}

/// Count visible satellites from a given surface point
fn count_visible_satellites(
    surface_point: &DVec3,
    satellite_positions: &[DVec3],
    earth_radius_km: f64,
) -> u32 {
    let mut visible_count = 0;

    // Check visibility for each satellite
    for &sat_pos in satellite_positions {
        // Pre-filter using hemisphere check
        if hemisphere_prefilter_ecef_dvec(*surface_point, sat_pos, earth_radius_km) {
            // Check line-of-sight visibility
            if los_visible_ecef_dvec(*surface_point, sat_pos, earth_radius_km) {
                visible_count += 1;
            }
        }
    }

    visible_count
}

fn apply_colors_to_mesh(mesh: &mut Mesh, vertex_counts: &[u32], config: &HeatmapConfig) {
    let Some(VertexAttributeValues::Float32x4(color_buffer)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_COLOR)
    else {
        return;
    };

    // Determine normalization range
    let (min_count, max_count) = match config.range_mode {
        RangeMode::Auto => {
            let min = *vertex_counts.iter().min().unwrap_or(&0);
            let max = *vertex_counts.iter().max().unwrap_or(&1);
            (min, max.max(1)) // Ensure max is at least 1 to avoid division by zero
        }
        RangeMode::Fixed => (0, config.fixed_max.unwrap_or(20)),
    };

    // Map counts to colors
    for (i, &count) in vertex_counts.iter().enumerate() {
        if count == 0 {
            // Zero count should be transparent
            color_buffer[i] = [0.0, 0.0, 0.0, 0.0];
        } else {
            let normalized = if max_count > min_count {
                (count - min_count) as f32 / (max_count - min_count) as f32
            } else {
                0.0
            };

            let mut color = turbo_colormap(normalized.clamp(0.0, 1.0));
            color[3] = config.color_alpha; // Apply alpha
            color_buffer[i] = color;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oblique_mesh_vertices_keep_near_horizon_satellites_visible() {
        let radius = EARTH_RADIUS_KM_F64;
        for vertex in [
            Vec3::new(1806.4813, -4963.2676, -3562.6172),
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::splat(1.0),
        ] {
            let surface = surface_point_ecef_km(vertex);
            assert!((surface.length() - radius).abs() < 1e-9);

            // At 2,500 km along the tangent, both satellites are in orbit.
            // Only the one above the observer's tangent plane is visible.
            let up = surface.normalize();
            let horizon = surface + up.cross(DVec3::Z).normalize() * 2500.0;
            let above = horizon + up;
            let below = horizon - up;
            assert_eq!(count_visible_satellites(&surface, &[above], radius), 1);
            assert_eq!(count_visible_satellites(&surface, &[below], radius), 0);
        }
    }

    #[test]
    fn block_culling_matches_the_serial_visibility_test() {
        let surface: Vec<_> = (-110..=110)
            .map(|i| {
                let (s, c) = (i as f64 * 0.03).sin_cos();
                DVec3::new(c, s, s * 0.7).normalize() * EARTH_RADIUS_KM_F64
            })
            .collect();
        let mut satellites: Vec<_> = (0..147)
            .map(|i| {
                let (s, c) = (i as f64 * 0.43).sin_cos();
                DVec3::new(s, c, (i as f64).sin()).normalize() * (6750.0 + (i % 7) as f64 * 350.0)
            })
            .collect();
        // Include an exact tangent and points just either side of the horizon.
        for x in [0.0, -1e-7, 1e-7] {
            satellites.push(DVec3::new(EARTH_RADIUS_KM_F64 + x, 3000.0, 0.0));
        }
        let expected: Vec<_> = surface
            .iter()
            .map(|point| count_visible_satellites(point, &satellites, EARTH_RADIUS_KM_F64))
            .collect();
        assert_eq!(count_chunk(&surface, &satellites), expected);
    }

    fn heatmap_app() -> App {
        let mut app = App::new();
        let mut meshes = Assets::<Mesh>::default();
        let handle = meshes.add(Sphere::new(6371.0).mesh().uv(32, 16));
        app.add_plugins((bevy::app::TaskPoolPlugin::default(), HeatmapPlugin))
            .insert_resource(meshes)
            .init_resource::<Assets<StandardMaterial>>()
            .insert_resource(EarthMeshHandle { handle })
            .insert_resource(SimulationTime {
                current_utc: DateTime::UNIX_EPOCH,
                time_scale: 1.0,
            })
            .insert_resource(HeatmapConfig {
                enabled: true,
                update_period_s: 60.0,
                chunk_size: 1,
                chunks_per_frame: 1,
                ..default()
            });
        app
    }

    #[test]
    fn single_satellite_fits_in_one_task_and_large_groups_use_the_base_size() {
        let config = HeatmapConfig::default();
        assert!(config.vertices_per_task(1) >= 65_341);
        assert_eq!(config.vertices_per_task(11_160), config.chunk_size);
    }

    #[test]
    fn motion_during_chunking_cannot_mix_epochs_or_publish_partial_counts() {
        let mut app = heatmap_app();
        let original = DVec3::X * 7000.0;
        let sat = app
            .world_mut()
            .spawn((Satellite, WorldEcefKm(original)))
            .id();
        app.update();
        let state = app.world().resource::<HeatmapState>();
        let expected: Vec<_> = state
            .surface
            .iter()
            .map(|point| count_visible_satellites(point, &[original], EARTH_RADIUS_KM_F64))
            .collect();
        assert!(expected.contains(&1));

        app.world_mut().get_mut::<WorldEcefKm>(sat).unwrap().0 = -original;
        app.world_mut().resource_mut::<SimulationTime>().current_utc +=
            chrono::Duration::minutes(5);
        let mut submitted = 0;
        let start = Instant::now();
        while let Some(job) = app.world().resource::<HeatmapState>().pending.as_ref() {
            assert!(job.next_vertex <= submitted + 64);
            assert!(job.tasks.len() <= 4);
            assert!(
                app.world()
                    .resource::<HeatmapState>()
                    .vertex_counts
                    .is_empty()
            );
            submitted = job.next_vertex;
            assert!(start.elapsed().as_secs() < 10, "heatmap failed to finish");
            std::thread::yield_now();
            app.update();
        }
        let state = app.world().resource::<HeatmapState>();
        assert_eq!(state.vertex_counts, expected);
        assert_eq!(state.published_utc, Some(DateTime::UNIX_EPOCH));
    }

    #[test]
    fn replacing_rewinding_clearing_and_disabling_discard_old_work() {
        let mut app = heatmap_app();
        let old = app
            .world_mut()
            .spawn((Satellite, WorldEcefKm(DVec3::X * 7000.0)))
            .id();
        app.update();
        app.world_mut().despawn(old);
        let new_position = DVec3::Y * 7000.0;
        let new = app
            .world_mut()
            .spawn((Satellite, WorldEcefKm(new_position)))
            .id();
        app.update();
        let job = app
            .world()
            .resource::<HeatmapState>()
            .pending
            .as_ref()
            .unwrap();
        assert_eq!(&*job.satellites, &[new_position]);
        let past = DateTime::UNIX_EPOCH - chrono::Duration::days(1);
        app.world_mut().resource_mut::<SimulationTime>().current_utc = past;
        app.update();
        let job = app
            .world()
            .resource::<HeatmapState>()
            .pending
            .as_ref()
            .unwrap();
        assert_eq!(job.utc, past);
        assert_eq!(job.next_vertex, 64);

        app.world_mut().resource_mut::<HeatmapConfig>().enabled = false;
        app.update();
        assert!(app.world().resource::<HeatmapState>().pending.is_none());
        app.world_mut().resource_mut::<HeatmapConfig>().enabled = true;
        app.update();
        assert!(app.world().resource::<HeatmapState>().pending.is_some());
        app.world_mut().despawn(new);
        app.update();
        let state = app.world().resource::<HeatmapState>();
        assert!(state.pending.is_none());
        assert!(state.vertex_counts.is_empty());
    }
}
