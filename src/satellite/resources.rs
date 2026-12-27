//! Satellite resources for managing satellite data

use bevy::prelude::*;
use std::collections::HashMap;

/// Represents a satellite group with its associated metadata
#[derive(Clone, Debug)]
pub struct SatelliteGroup {
    /// Human-readable name for the group
    pub name: String,
    /// Color assigned to all satellites in this group
    pub color: Color,
}

/// Resource for managing satellite groups and their colors
#[derive(Resource, Default)]
pub struct GroupRegistry {
    /// Maps group URL to group metadata
    pub groups: HashMap<String, SatelliteGroup>,
}

/// Resource for configuring orbit trail behavior
#[derive(Resource)]
pub struct OrbitTrailConfig {
    /// Maximum number of trail points per satellite
    pub max_points: usize,
    /// Minimum time between trail point updates in seconds
    pub update_interval_seconds: f32,
}

impl Default for OrbitTrailConfig {
    fn default() -> Self {
        Self {
            max_points: 1000,
            update_interval_seconds: 2.0, // Update every 2 seconds
        }
    }
}

/// Current trail load, including any automatic reduction in sample density.
#[derive(Resource, Default, PartialEq)]
pub struct TrailStats {
    pub reduced: bool,
    pub points: usize,
    pub segments: usize,
}

/// Resource for tracking the selected satellite for camera focus
#[derive(Resource)]
pub struct SelectedSatellite {
    /// One-time camera movement to satellite (existing behavior)
    pub selected: Option<u32>,
    /// Continuous camera tracking of satellite (new behavior)
    pub tracking: Option<u32>,
    /// Distance offset from satellite for tracking camera (in km)
    pub tracking_offset: f32,
    /// Smooth interpolation factor for camera movement (0.0 to 1.0)
    pub smooth_factor: f32,
}

impl Default for SelectedSatellite {
    fn default() -> Self {
        Self {
            selected: None,
            tracking: None,
            tracking_offset: 5000.0, // 5000 km default offset
            smooth_factor: 0.1,      // Smooth camera movement
        }
    }
}

/// Resource for configuring satellite rendering properties
#[derive(Resource)]
pub struct SatelliteRenderConfig {
    /// Radius of satellite spheres in kilometers
    pub sphere_radius: f32,
    /// Emissive intensity multiplier for satellite materials
    pub emissive_intensity: f32,
}

impl Default for SatelliteRenderConfig {
    fn default() -> Self {
        Self {
            sphere_radius: 100.0,
            emissive_intensity: 1.5,
        }
    }
}

/// Shared render assets for satellites
#[derive(Resource, Clone)]
pub struct SatelliteRenderAssets {
    pub sphere_mesh: Handle<Mesh>,
}

/// Shared materials for satellite groups (keyed by group URL).
#[derive(Resource, Default)]
pub struct GroupMaterialCache {
    pub materials: HashMap<String, Handle<StandardMaterial>>,
}

/// Resource for O(1) NORAD ID to Entity lookups
#[derive(Resource, Default)]
pub struct NoradIndex {
    pub map: HashMap<u32, Entity>,
}

/// Resource for golden-angle color assignment
#[derive(Resource)]
pub struct ColorHueCounter {
    pub next_hue: f32,
}

impl Default for ColorHueCounter {
    fn default() -> Self {
        Self { next_hue: 0.0 }
    }
}
