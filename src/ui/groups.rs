//! Predefined satellite groups for easy selection

use crate::satellite::resources::{GroupRegistry, SatelliteGroup};
use bevy::prelude::*;

/// Predefined satellite groups available on Celestrak
pub const SATELLITE_GROUPS: &[(&str, &str)] = &[
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=geo&FORMAT=CSV",
        "Active Geosynchronous",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=analyst&FORMAT=CSV",
        "Analyst",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=amateur&FORMAT=CSV",
        "Amateur Radio",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=argos&FORMAT=CSV",
        "ARGOS Data Collection",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=beidou&FORMAT=CSV",
        "Beidou",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=cubesat&FORMAT=CSV",
        "CubeSats",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=dmc&FORMAT=CSV",
        "Disaster Monitoring",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=resource&FORMAT=CSV",
        "Earth Resources",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=education&FORMAT=CSV",
        "Education",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=engineering&FORMAT=CSV",
        "Engineering",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=eutelsat&FORMAT=CSV",
        "Eutelsat",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=x-comm&FORMAT=CSV",
        "Experimental Communications",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=galileo&FORMAT=CSV",
        "Galileo",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?SPECIAL=gpz&FORMAT=CSV",
        "GEO Protected Zone",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=geodetic&FORMAT=CSV",
        "Geodetic",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=glo-ops&FORMAT=CSV",
        "GLONASS Operational",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=globalstar&FORMAT=CSV",
        "Globalstar",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=goes&FORMAT=CSV",
        "GOES",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=gorizont&FORMAT=CSV",
        "Gorizont",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=gps-ops&FORMAT=CSV",
        "GPS Operational",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=hulianwang&FORMAT=CSV",
        "Hulianwang Digui",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=intelsat&FORMAT=CSV",
        "Intelsat",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=iridium-NEXT&FORMAT=CSV",
        "Iridium NEXT",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=iridium&FORMAT=CSV",
        "Iridium",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=last-30-days&FORMAT=CSV",
        "Last 30 Days Launches",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=movers&FORMAT=CSV",
        "Movers",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=military&FORMAT=CSV",
        " Miscellaneous Military",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=molniya&FORMAT=CSV",
        "Molniya",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=nnss&FORMAT=CSV",
        "Navy Navigation Satellite System",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=noaa&FORMAT=CSV",
        "NOAA",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=oneweb&FORMAT=CSV",
        "OneWeb",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=kuiper&FORMAT=CSV",
        "Kuiper",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=orbcomm&FORMAT=CSV",
        "Orbcomm",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=other-comm&FORMAT=CSV",
        "Other Communications",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=planet&FORMAT=CSV",
        "Planet Labs",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=qianfan&FORMAT=CSV",
        "Qianfan",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=radar&FORMAT=CSV",
        "Radar Calibration",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=raduga&FORMAT=CSV",
        "Raduga",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=musson&FORMAT=CSV",
        "Russian LEO Navigation",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=sarsat&FORMAT=CSV",
        "Search & Rescue",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=satnogs&FORMAT=CSV",
        "SatNOGS",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=sbas&FORMAT=CSV",
        "Satellite-Based Augmentation System",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=science&FORMAT=CSV",
        "Space & Earth Science",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=ses&FORMAT=CSV",
        "SES",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=spire&FORMAT=CSV",
        "Spire Global",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=starlink&FORMAT=CSV",
        "Starlink",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=swarm&FORMAT=CSV",
        "Swarm Technologies",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=tdrss&FORMAT=CSV",
        "Tracking & Data Relay",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=telesat&FORMAT=CSV",
        "Telesat",
    ),
    (
        "https://celestrak.org/NORAD/elements/gp.php?GROUP=weather&FORMAT=CSV",
        "Weather",
    ),
];

/// Creates default colors for satellite groups using golden angle distribution
///
/// Uses the golden angle (137.5°) to distribute hues evenly around the color wheel,
/// ensuring maximum color distinction between adjacent groups.
/// Colors use high saturation (0.95) and medium-high lightness (0.65) for vibrancy.
pub fn create_default_group_colors(count: usize) -> Vec<Color> {
    const GOLDEN_ANGLE: f32 = 137.5;
    const SATURATION: f32 = 0.95;
    const LIGHTNESS: f32 = 0.65;

    (0..count)
        .map(|i| {
            let hue = (i as f32 * GOLDEN_ANGLE) % 360.0;
            Color::hsl(hue, SATURATION, LIGHTNESS)
        })
        .collect()
}

/// Initializes the `GroupRegistry` with all satellite groups and their default colors
///
/// Creates a `GroupRegistry` resource populated with all predefined satellite groups
/// from `SATELLITE_GROUPS`, each assigned a distinct color using golden angle distribution.
pub fn initialize_group_registry() -> GroupRegistry {
    let colors = create_default_group_colors(SATELLITE_GROUPS.len());

    let mut registry = GroupRegistry::default();

    for ((url, name), color) in SATELLITE_GROUPS.iter().zip(colors.iter()) {
        registry.groups.insert(
            url.to_string(),
            SatelliteGroup {
                name: name.to_string(),
                color: *color,
            },
        );
    }

    registry
}
