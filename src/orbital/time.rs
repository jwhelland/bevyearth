//! Time management for orbital mechanics

use bevy::math::DVec3;
use bevy::prelude::*;
use chrono::{DateTime, Duration, Utc};
use std::time::Duration as RealDuration;

use crate::core::coordinates::{eci_to_ecef_km, gmst_rad_with_dut1, julian_date_utc};

#[cfg(test)]
use chrono::{Datelike, TimeZone, Timelike};

/// Simulation time resource
#[derive(Resource)]
pub struct SimulationTime {
    pub current_utc: DateTime<Utc>,
    pub time_scale: f32,
}

impl Default for SimulationTime {
    fn default() -> Self {
        Self {
            current_utc: Utc::now(),
            time_scale: 1.0,
        }
    }
}

impl SimulationTime {
    pub(crate) fn scaled_duration(&self, elapsed: RealDuration) -> Duration {
        let scaled = elapsed.mul_f64(f64::from(self.time_scale.max(0.0)));
        Duration::from_std(scaled).expect("simulation step fits in chrono")
    }

    fn advance_by(&mut self, elapsed: RealDuration) {
        self.current_utc += self.scaled_duration(elapsed);
    }
}

/// Bevy caps virtual time during stalls. Use the full real interval so that
/// returning to 1x also preserves any offset accumulated during fast-forward.
pub fn advance_simulation_clock(time: Res<Time<Real>>, mut sim_time: ResMut<SimulationTime>) {
    if !time.delta().is_zero() && sim_time.time_scale > 0.0 {
        sim_time.advance_by(time.delta());
    }
}

/// Resource for UT1-UTC (DUT1) seconds used in GMST computation.
/// Defaults to 0.0 which is acceptable for visualization.
#[derive(Resource, Deref, DerefMut)]
pub struct Dut1(pub f64);

impl Default for Dut1 {
    fn default() -> Self {
        Self(0.0)
    }
}

/// Approximate sun direction in ECEF coordinates for a given UTC time.
/// Returns a unit vector pointing from Earth to the Sun (ECEF).
pub fn sun_direction_from_utc(utc: DateTime<Utc>, dut1_seconds: f64) -> DVec3 {
    let jd = julian_date_utc(utc);
    let days = jd - 2451545.0; // Days since J2000.0

    let mean_long_deg = 280.460 + 0.9856474 * days;
    let mean_anom_deg = 357.528 + 0.9856003 * days;

    let mean_long = mean_long_deg.to_radians();
    let mean_anom = mean_anom_deg.to_radians();

    let ecliptic_long = mean_long
        + (1.915_f64.to_radians() * mean_anom.sin())
        + (0.020_f64.to_radians() * (2.0 * mean_anom).sin());

    let obliquity = (23.439 - 0.0000004 * days).to_radians();

    let eci = DVec3::new(
        ecliptic_long.cos(),
        obliquity.cos() * ecliptic_long.sin(),
        obliquity.sin() * ecliptic_long.sin(),
    );

    let gmst = gmst_rad_with_dut1(utc, dut1_seconds);
    let ecef = eci_to_ecef_km(eci, gmst);

    ecef.normalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::{TimePlugin, TimeUpdateStrategy};

    fn test_advance_time(sim_time: &mut SimulationTime, delta_seconds: f32) {
        sim_time.advance_by(RealDuration::from_secs_f32(delta_seconds));
    }

    #[test]
    fn real_clock_survives_stalls_and_keeps_the_fast_forward_offset() {
        let start = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let interval = RealDuration::new(60, 123_456_789);
        let step = Duration::from_std(interval).unwrap();
        let mut app = App::new();
        app.add_plugins((TimePlugin, crate::orbital::OrbitalPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(interval))
            .insert_resource(SimulationTime {
                current_utc: start,
                time_scale: 1.0,
            });

        // Bevy establishes its real-time baseline on the first update.
        app.update();
        assert_eq!(app.world().resource::<SimulationTime>().current_utc, start);
        app.update();
        assert_eq!(
            app.world().resource::<SimulationTime>().current_utc,
            start + step
        );
        app.world_mut().resource_mut::<SimulationTime>().time_scale = 1000.0;
        app.update();
        app.world_mut().resource_mut::<SimulationTime>().time_scale = 1.0;
        app.update();
        assert_eq!(
            app.world().resource::<SimulationTime>().current_utc,
            start + step * 1002
        );
    }

    #[test]
    fn resetting_during_input_does_not_count_the_last_frame_twice() {
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let mut app = App::new();
        app.add_plugins((TimePlugin, crate::orbital::OrbitalPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(RealDuration::from_secs(
                60,
            )));
        app.update();
        app.add_systems(PreUpdate, move |mut clock: ResMut<SimulationTime>| {
            clock.current_utc = now;
        });
        app.update();
        assert_eq!(app.world().resource::<SimulationTime>().current_utc, now);
    }

    #[test]
    fn test_simulation_time_default() {
        let sim_time = SimulationTime::default();
        assert_eq!(sim_time.time_scale, 1.0);
        // Just check that current_utc is set to something reasonable
        assert!(sim_time.current_utc.timestamp() > 0);
    }

    // Additional edge case tests for Phase 2
    #[test]
    fn test_advance_simulation_clock_with_leap_seconds() {
        // Test time advancement across potential leap second boundaries
        let mut sim_time = SimulationTime {
            current_utc: Utc.with_ymd_and_hms(2016, 12, 31, 23, 59, 59).unwrap(),
            time_scale: 1.0,
        };

        // Simulate advancing by 2 seconds (crossing into new year)
        test_advance_time(&mut sim_time, 2.0);

        // Should advance to 2017-01-01 00:00:01
        assert_eq!(sim_time.current_utc.year(), 2017);
        assert_eq!(sim_time.current_utc.month(), 1);
        assert_eq!(sim_time.current_utc.day(), 1);
        assert_eq!(sim_time.current_utc.hour(), 0);
        assert_eq!(sim_time.current_utc.minute(), 0);
        assert_eq!(sim_time.current_utc.second(), 1);
    }

    #[test]
    fn test_advance_simulation_clock_leap_year_boundary() {
        // Test advancing across leap day boundary
        let mut sim_time = SimulationTime {
            current_utc: Utc.with_ymd_and_hms(2000, 2, 28, 23, 59, 58).unwrap(),
            time_scale: 1.0,
        };

        // Advance by 2 seconds to cross into leap day
        test_advance_time(&mut sim_time, 2.0);

        // Should be on Feb 29, 2000
        assert_eq!(sim_time.current_utc.year(), 2000);
        assert_eq!(sim_time.current_utc.month(), 2);
        assert_eq!(sim_time.current_utc.day(), 29);
        assert_eq!(sim_time.current_utc.hour(), 0);
        assert_eq!(sim_time.current_utc.minute(), 0);
        assert_eq!(sim_time.current_utc.second(), 0);

        // Advance by 24 hours to cross into March
        test_advance_time(&mut sim_time, 24.0 * 3600.0);

        // Should be March 1, 2000
        assert_eq!(sim_time.current_utc.year(), 2000);
        assert_eq!(sim_time.current_utc.month(), 3);
        assert_eq!(sim_time.current_utc.day(), 1);
    }

    #[test]
    fn test_advance_simulation_clock_non_leap_year() {
        // Test that non-leap years don't have Feb 29
        let mut sim_time = SimulationTime {
            current_utc: Utc.with_ymd_and_hms(1900, 2, 28, 12, 0, 0).unwrap(),
            time_scale: 1.0,
        };

        // Advance by 12 hours to cross into March (skipping Feb 29)
        test_advance_time(&mut sim_time, 12.0 * 3600.0);

        // Should be March 1, 1900 (1900 was not a leap year)
        assert_eq!(sim_time.current_utc.year(), 1900);
        assert_eq!(sim_time.current_utc.month(), 3);
        assert_eq!(sim_time.current_utc.day(), 1);
    }

    #[test]
    fn test_advance_simulation_clock_with_high_time_scale() {
        // Test time advancement with high time scale factors
        let mut sim_time = SimulationTime {
            current_utc: Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap(),
            time_scale: 3600.0, // 1 real second = 1 simulated hour
        };

        let original_time = sim_time.current_utc;

        // Advance by 1 real second (should be 1 simulated hour)
        test_advance_time(&mut sim_time, 1.0);

        let time_diff = sim_time.current_utc - original_time;
        assert_eq!(time_diff.num_seconds(), 3600);

        // Test with fractional time scale
        sim_time.time_scale = 86400.0; // 1 real second = 1 simulated day
        let before_day_advance = sim_time.current_utc;

        test_advance_time(&mut sim_time, 1.0);

        let day_diff = sim_time.current_utc - before_day_advance;
        assert_eq!(day_diff.num_seconds(), 86400);
    }

    #[test]
    fn test_advance_simulation_clock_with_fractional_seconds() {
        // Test precise fractional second handling
        let mut sim_time = SimulationTime {
            current_utc: Utc.with_ymd_and_hms(2024, 6, 15, 12, 30, 45).unwrap(),
            time_scale: 1.0,
        };

        let original_time = sim_time.current_utc;

        // Advance by 0.5 seconds
        test_advance_time(&mut sim_time, 0.5);

        let time_diff = sim_time.current_utc - original_time;
        let nanos_diff = time_diff.num_nanoseconds().unwrap();

        // Should be exactly 500,000,000 nanoseconds
        assert_eq!(nanos_diff, 500_000_000);

        // Test with very small fractional seconds
        let before_micro = sim_time.current_utc;
        test_advance_time(&mut sim_time, 0.000001);

        let micro_diff = sim_time.current_utc - before_micro;
        let micro_nanos = micro_diff.num_nanoseconds().unwrap();
        assert_eq!(micro_nanos, 1000); // 1 microsecond = 1000 nanoseconds
    }

    #[test]
    fn test_advance_simulation_clock_negative_time_scale() {
        // Test that negative time scales are handled (clamped to 0)
        let mut sim_time = SimulationTime {
            current_utc: Utc.with_ymd_and_hms(2024, 6, 15, 12, 0, 0).unwrap(),
            time_scale: -1.0, // Negative time scale
        };

        let original_time = sim_time.current_utc;

        // Try to advance by 1 second with negative scale
        test_advance_time(&mut sim_time, 1.0);

        // Time should not change (negative scale clamped to 0)
        assert_eq!(sim_time.current_utc, original_time);
    }

    #[test]
    fn test_advance_simulation_clock_zero_time_scale() {
        // Test that zero time scale pauses simulation
        let mut sim_time = SimulationTime {
            current_utc: Utc.with_ymd_and_hms(2024, 6, 15, 12, 0, 0).unwrap(),
            time_scale: 0.0,
        };

        let original_time = sim_time.current_utc;

        // Try to advance by 1 second with zero scale
        test_advance_time(&mut sim_time, 1.0);

        // Time should not change
        assert_eq!(sim_time.current_utc, original_time);
    }

    #[test]
    fn test_advance_simulation_clock_extreme_time_scales() {
        // Test with very large time scales
        let mut sim_time = SimulationTime {
            current_utc: Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap(),
            time_scale: 365.25 * 24.0 * 3600.0, // 1 real second = 1 simulated year
        };

        let original_time = sim_time.current_utc;
        let original_year = sim_time.current_utc.year();

        // Advance by 1 real second (should be ~1 simulated year)
        test_advance_time(&mut sim_time, 1.0);

        // Should advance by approximately 1 year
        let year_diff = sim_time.current_utc.year() - original_year;
        // With such a large time scale, we expect significant advancement
        assert!(
            year_diff >= 0,
            "Should advance time, got {} year difference",
            year_diff
        );

        // Check that time actually advanced significantly
        let time_diff = sim_time.current_utc - original_time;
        let seconds_diff = time_diff.num_seconds();
        assert!(
            seconds_diff > 1000000,
            "Should advance by many seconds, got {}",
            seconds_diff
        );

        // Test with very small time scale
        sim_time.time_scale = 1e-6; // Very slow simulation
        let before_slow = sim_time.current_utc;

        test_advance_time(&mut sim_time, 1.0);

        let slow_diff = sim_time.current_utc - before_slow;
        let slow_nanos = slow_diff.num_nanoseconds().unwrap_or(0);

        // Should advance by ~1 microsecond
        assert!(
            slow_nanos > 0 && slow_nanos < 10000,
            "Slow advance should be small: {} ns",
            slow_nanos
        );
    }

    #[test]
    fn test_dut1_resource_default() {
        let dut1 = Dut1::default();
        assert_eq!(*dut1, 0.0);
    }

    #[test]
    fn test_dut1_resource_deref() {
        let mut dut1 = Dut1(0.5);
        assert_eq!(*dut1, 0.5);

        // Test DerefMut
        *dut1 = -0.3;
        assert_eq!(*dut1, -0.3);
    }

    #[test]
    fn test_simulation_time_consistency_across_boundaries() {
        // Test that simulation time remains consistent across various boundaries
        let test_cases = vec![
            // (start_time, advance_seconds, expected_final_components)
            (
                Utc.with_ymd_and_hms(2023, 12, 31, 23, 59, 59).unwrap(),
                2.0,
                (2024, 1, 1, 0, 0, 1),
            ),
            (
                Utc.with_ymd_and_hms(2024, 2, 28, 23, 59, 59).unwrap(),
                2.0,
                (2024, 2, 29, 0, 0, 1), // 2024 is a leap year
            ),
            (
                Utc.with_ymd_and_hms(2024, 6, 30, 23, 59, 59).unwrap(),
                2.0,
                (2024, 7, 1, 0, 0, 1),
            ),
        ];

        for (start_time, advance_sec, (exp_year, exp_month, exp_day, exp_hour, exp_min, exp_sec)) in
            test_cases
        {
            let mut sim_time = SimulationTime {
                current_utc: start_time,
                time_scale: 1.0,
            };

            test_advance_time(&mut sim_time, advance_sec as f32);

            assert_eq!(sim_time.current_utc.year(), exp_year);
            assert_eq!(sim_time.current_utc.month(), exp_month);
            assert_eq!(sim_time.current_utc.day(), exp_day);
            assert_eq!(sim_time.current_utc.hour(), exp_hour);
            assert_eq!(sim_time.current_utc.minute(), exp_min);
            assert_eq!(sim_time.current_utc.second(), exp_sec);
        }
    }
}
