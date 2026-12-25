//! Persistent GP snapshots and read-only compatibility with the legacy TLE cache.

use crate::tle::parser::validate_elements;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Duration, Utc};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sgp4::Elements;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Snapshot {
    pub cached_at: DateTime<Utc>,
    pub elements: Vec<Elements>,
}

impl Snapshot {
    pub fn recent(&self, now: DateTime<Utc>) -> bool {
        now.signed_duration_since(self.cached_at) < Duration::hours(2)
    }

    pub fn epoch_valid(&self, now: DateTime<Utc>, expiration_days: i64) -> bool {
        self.elements.iter().all(|e| {
            now.signed_duration_since(e.datetime.and_utc()) < Duration::days(expiration_days)
        })
    }
}

#[derive(Deserialize)]
struct LegacyTle {
    norad: u32,
    name: Option<String>,
    line1: String,
    line2: String,
    cached_at: DateTime<Utc>,
}

pub(super) struct GpCache {
    legacy_dir: PathBuf,
    gp_dir: PathBuf,
}

impl GpCache {
    pub fn new() -> Result<Self> {
        let dirs = ProjectDirs::from("", "", "bevyearth").context("no cache directory")?;
        Self::new_in_dir(dirs.cache_dir().join("tle"))
    }

    pub fn new_in_dir(legacy_dir: PathBuf) -> Result<Self> {
        let gp_dir = legacy_dir.join("gp");
        fs::create_dir_all(&gp_dir)?;
        Ok(Self { legacy_dir, gp_dir })
    }

    pub fn read(&self, key: &str) -> Result<Option<Snapshot>> {
        let snapshot: Option<Snapshot> = read_json(&self.gp_dir.join(format!("{key}.json")))?;
        if let Some(ref snapshot) = snapshot {
            ensure!(!snapshot.elements.is_empty(), "empty cached snapshot");
            for e in &snapshot.elements {
                validate_elements(e)?;
            }
        }
        Ok(snapshot)
    }

    pub fn write(&self, key: &str, snapshot: &Snapshot) -> Result<()> {
        write_json(&self.gp_dir.join(format!("{key}.json")), snapshot)
    }

    pub fn read_legacy(&self, norad: u32) -> Result<Option<Snapshot>> {
        let entry: Option<LegacyTle> = read_json(&self.legacy_dir.join(format!("{norad}.json")))?;
        let Some(entry) = entry else {
            return Ok(None);
        };
        let elements =
            Elements::from_tle(entry.name, entry.line1.as_bytes(), entry.line2.as_bytes())?;
        ensure!(
            entry.norad == norad && elements.norad_id == u64::from(norad),
            "legacy cache ID mismatch"
        );
        validate_elements(&elements)?;
        Ok(Some(Snapshot {
            cached_at: entry.cached_at,
            elements: vec![elements],
        }))
    }

    pub fn last_attempt(&self, key: &str) -> Result<Option<DateTime<Utc>>> {
        read_json(&self.gp_dir.join(format!("{key}.attempt.json")))
    }

    pub fn record_attempt(&self, key: &str, now: DateTime<Utc>) -> Result<()> {
        write_json(&self.gp_dir.join(format!("{key}.attempt.json")), &now)
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(contents) => Ok(Some(serde_json::from_slice(&contents)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    // Do not overwrite the last good snapshot until serialization and writing succeed.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec(value)?)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}
