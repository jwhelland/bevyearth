//! TLE data types and communication structures

use bevy::prelude::*;
use chrono::{DateTime, Utc};
use std::sync::{
    Arc, Mutex,
    mpsc::{Receiver, Sender},
};

/// Epoch of the general perturbations orbital elements
#[derive(Clone)]
pub struct TleData {
    pub epoch_utc: DateTime<Utc>,
}

/// Commands for the TLE fetcher worker thread
#[derive(Debug)]
pub enum FetchCommand {
    /// Fetch a single satellite by NORAD ID
    Fetch(u32),
    /// Fetch all satellites in a Celestrak group (e.g., "weather")
    FetchGroup { group: String },
}

/// Results from the TLE fetcher worker thread
#[derive(Debug)]
pub enum FetchResultMsg {
    Success {
        norad: u32,
        elements: sgp4::Elements,
        group: Option<String>,
        warning: Option<String>,
    },
    Failure {
        norad: u32,
        error: String,
    },
    GroupDone {
        group: String,
        count: usize,
        warning: Option<String>,
    },
    GroupFailure {
        group: String,
        error: String,
    },
}

/// Resource containing channels for communicating with the TLE worker thread
#[derive(Resource)]
pub struct FetchChannels {
    pub cmd_tx: Sender<FetchCommand>,
    pub res_rx: Arc<Mutex<Receiver<FetchResultMsg>>>,
}

/// Configuration for GP disk caching
#[derive(Resource, Clone)]
pub struct TleCacheConfig {
    /// Whether disk caching is enabled
    pub enabled: bool,
    /// Number of days before cached orbital elements are considered expired
    pub expiration_days: i64,
    /// Enable verbose cache logging
    pub verbose_logging: bool,
}

impl Default for TleCacheConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            expiration_days: 7,
            verbose_logging: false,
        }
    }
}
