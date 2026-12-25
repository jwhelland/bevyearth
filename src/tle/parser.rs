//! CelesTrak GP CSV parsing. The OMM fields retain their published units.

use anyhow::{Context, Result, ensure};
use chrono::NaiveDateTime;
use serde::Deserialize;
use sgp4::{Classification, Elements};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
struct GpRow {
    object_name: Option<String>,
    object_id: Option<String>,
    epoch: String,
    mean_motion: f64,
    eccentricity: f64,
    inclination: f64,
    ra_of_asc_node: f64,
    arg_of_pericenter: f64,
    mean_anomaly: f64,
    ephemeris_type: u8,
    classification_type: Classification,
    norad_cat_id: u64,
    element_set_no: u64,
    rev_at_epoch: u64,
    bstar: f64,
    mean_motion_dot: f64,
    mean_motion_ddot: f64,
}

impl GpRow {
    fn into_elements(self) -> Result<Elements> {
        let datetime =
            NaiveDateTime::parse_from_str(self.epoch.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S%.f")
                .context("invalid UTC GP epoch")?;
        let elements = Elements {
            object_name: self.object_name,
            international_designator: self.object_id,
            norad_id: self.norad_cat_id,
            classification: self.classification_type,
            datetime,
            mean_motion_dot: self.mean_motion_dot,
            mean_motion_ddot: self.mean_motion_ddot,
            drag_term: self.bstar,
            element_set_number: self.element_set_no,
            inclination: self.inclination,
            right_ascension: self.ra_of_asc_node,
            eccentricity: self.eccentricity,
            argument_of_perigee: self.arg_of_pericenter,
            mean_anomaly: self.mean_anomaly,
            mean_motion: self.mean_motion,
            revolution_number: self.rev_at_epoch,
            ephemeris_type: self.ephemeris_type,
        };
        validate_elements(&elements)?;
        Ok(elements)
    }
}

pub(super) fn validate_elements(e: &Elements) -> Result<()> {
    ensure!(
        (1..=999_999_999).contains(&e.norad_id),
        "invalid catalog ID"
    );
    ensure!(e.ephemeris_type == 0, "unsupported GP ephemeris type");
    ensure!(
        [
            e.mean_motion_dot,
            e.mean_motion_ddot,
            e.drag_term,
            e.inclination,
            e.right_ascension,
            e.eccentricity,
            e.argument_of_perigee,
            e.mean_anomaly,
            e.mean_motion
        ]
        .iter()
        .all(|v| v.is_finite()),
        "non-finite GP element"
    );
    ensure!(
        (0.0..1.0).contains(&e.eccentricity)
            && e.mean_motion > 0.0
            && (0.0..=180.0).contains(&e.inclination),
        "invalid orbital elements"
    );
    sgp4::Constants::from_elements(e).context("invalid SGP4 elements")?;
    Ok(())
}

pub(super) fn parse_gp_csv(body: &str) -> Result<Vec<Elements>> {
    // Empty or invalid responses must not replace a last-known-good snapshot.
    if body.trim().eq_ignore_ascii_case("No GP data found") {
        return Ok(Vec::new());
    }
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(body.trim_start_matches('\u{feff}').as_bytes());
    let headers = reader.headers()?.clone();
    for required in [
        "EPOCH",
        "NORAD_CAT_ID",
        "MEAN_MOTION",
        "ECCENTRICITY",
        "INCLINATION",
        "RA_OF_ASC_NODE",
        "ARG_OF_PERICENTER",
        "MEAN_ANOMALY",
        "EPHEMERIS_TYPE",
        "CLASSIFICATION_TYPE",
        "ELEMENT_SET_NO",
        "REV_AT_EPOCH",
        "BSTAR",
        "MEAN_MOTION_DOT",
        "MEAN_MOTION_DDOT",
    ] {
        ensure!(
            headers.iter().any(|h| h == required),
            "missing CSV column {required}"
        );
    }
    let mut entries = Vec::new();
    let mut ids = HashSet::new();
    for row in reader.deserialize::<GpRow>() {
        let element = row.context("invalid GP CSV row")?.into_elements()?;
        ensure!(
            ids.insert(element.norad_id),
            "duplicate catalog ID {}",
            element.norad_id
        );
        entries.push(element);
    }
    Ok(entries)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    // ISS OMM example from sgp4 docs plus a synthetic six-digit-ID row.
    pub(crate) const CSV: &str = "OBJECT_NAME,OBJECT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,EPHEMERIS_TYPE,CLASSIFICATION_TYPE,NORAD_CAT_ID,ELEMENT_SET_NO,REV_AT_EPOCH,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\nISS (ZARYA),1998-067A,2020-07-12T01:19:07.402656,15.49560532,0.0001771,51.6435,225.4004,44.9625,5.1087,0,U,25544,999,23587,0.0049645,0.00289036,0\n\"SYNTHETIC, SIX-DIGIT\",,2026-12-10T00:00:00.123456,13.0,0.001,87.9,225.4,44.9,5.1,0,U,101605,999,1,0.0001,0,0\n";

    #[test]
    fn parses_both_catalog_widths_and_utc_epoch() {
        let elements = parse_gp_csv(CSV).unwrap();
        assert_eq!(elements.len(), 2);
        assert_eq!(elements[0].norad_id, 25544);
        assert_eq!(elements[1].norad_id, 101605);
        assert_eq!(
            elements[1].object_name.as_deref(),
            Some("SYNTHETIC, SIX-DIGIT")
        );
        assert_eq!(elements[1].international_designator, None);
        assert_eq!(
            elements[1].datetime.and_utc().to_rfc3339(),
            "2026-12-10T00:00:00.123456+00:00"
        );
        for e in elements {
            let constants = sgp4::Constants::from_elements(&e).unwrap();
            let prediction = constants.propagate(sgp4::MinutesSinceEpoch(0.0)).unwrap();
            assert!(prediction.position.iter().all(|x| x.is_finite()));
        }
    }

    #[test]
    fn csv_and_legacy_tle_produce_matching_iss_positions() {
        // Equivalent representations of the TLE example from sgp4's tests.
        let tle = Elements::from_tle(
            Some("ISS (ZARYA)".to_owned()),
            b"1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927",
            b"2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537",
        )
        .unwrap();
        let csv = format!(
            "{}\nISS (ZARYA),1998-067A,2008-09-20T12:25:40.104192001,15.72125391,0.0006703,51.6416,247.4627,130.5360,325.0288,0,U,25544,292,56353,-0.000011606,-0.00002182,0\n",
            CSV.lines().next().unwrap()
        );
        let gp = parse_gp_csv(&csv).unwrap().remove(0);
        assert_eq!(tle.datetime, gp.datetime);
        let t = sgp4::Constants::from_elements(&tle).unwrap();
        let g = sgp4::Constants::from_elements(&gp).unwrap();
        for minutes in [0.0, 10.0, 60.0] {
            let a = t.propagate(sgp4::MinutesSinceEpoch(minutes)).unwrap();
            let b = g.propagate(sgp4::MinutesSinceEpoch(minutes)).unwrap();
            for (x, y) in a.position.iter().zip(b.position.iter()) {
                assert!((x - y).abs() < 1e-6, "TEME position mismatch");
            }
        }
    }

    #[test]
    fn malformed_and_empty_responses_are_distinct() {
        assert!(parse_gp_csv("<html>Error</html>").is_err());
        assert!(parse_gp_csv(&CSV.replace("13.0,0.001", "NaN,0.001")).is_err());
        assert!(parse_gp_csv(&CSV.replace("101605", "25544")).is_err());
        assert!(parse_gp_csv("No GP data found").unwrap().is_empty());
        assert!(
            parse_gp_csv(CSV.lines().next().unwrap())
                .unwrap()
                .is_empty()
        );
    }
}
