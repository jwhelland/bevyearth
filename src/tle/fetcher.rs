//! General perturbations data worker. Keep the network and cache policy here,
//! independent of Bevy's rendering and orbital propagation systems.

use crate::tle::cache::{GpCache, Snapshot};
use crate::tle::parser::parse_gp_csv;
use crate::tle::types::{FetchChannels, FetchCommand, FetchResultMsg};
use chrono::{DateTime, Duration, Utc};
use sgp4::Elements;
use std::{
    collections::HashMap,
    future::Future,
    io::Read,
    sync::{Arc, Mutex, mpsc},
    thread,
};

const GP_ENDPOINT: &str = "https://celestrak.org/NORAD/elements/gp.php";

#[derive(Debug, Clone)]
enum Query {
    Satellite(u32),
    Group { parameter: String, value: String },
}

impl Query {
    fn group(url: &str) -> anyhow::Result<Self> {
        let url = reqwest::Url::parse(url)?;
        anyhow::ensure!(
            url.scheme() == "https"
                && url.host_str() == Some("celestrak.org")
                && url.path() == "/NORAD/elements/gp.php",
            "invalid CelesTrak group URL"
        );
        let (parameter, value) = url
            .query_pairs()
            .find(|(key, _)| key == "GROUP" || key == "SPECIAL")
            .ok_or_else(|| anyhow::anyhow!("missing CelesTrak group query"))?;
        anyhow::ensure!(
            !value.is_empty()
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "invalid group identifier"
        );
        Ok(Self::Group {
            parameter: parameter.into_owned(),
            value: value.into_owned(),
        })
    }

    fn key(&self) -> String {
        match self {
            Self::Satellite(id) => format!("sat-{id}"),
            Self::Group { parameter, value } => format!(
                "{}-{}",
                parameter.to_ascii_lowercase(),
                value.to_ascii_lowercase()
            ),
        }
    }

    fn url(&self) -> String {
        match self {
            Self::Satellite(id) => format!("{GP_ENDPOINT}?CATNR={id}&FORMAT=CSV"),
            Self::Group { parameter, value } => {
                format!("{GP_ENDPOINT}?{parameter}={value}&FORMAT=CSV")
            }
        }
    }

    fn valid_snapshot(&self, snapshot: &Snapshot) -> bool {
        match self {
            Self::Satellite(id) => {
                snapshot.elements.len() == 1 && snapshot.elements[0].norad_id == u64::from(*id)
            }
            Self::Group { .. } => !snapshot.elements.is_empty(),
        }
    }
}

#[derive(Debug)]
struct DownloadError {
    message: String,
    http_status: bool,
}

impl DownloadError {
    fn other(error: impl std::fmt::Display) -> Self {
        Self {
            message: error.to_string(),
            http_status: false,
        }
    }
    fn http(status: reqwest::StatusCode) -> Self {
        Self {
            message: format!(
                "CelesTrak returned HTTP {status}; downloads stopped for this session. Investigate before restarting."
            ),
            http_status: true,
        }
    }
}

// Disable redirects and retries so any non-200 response reaches our policy guard.
fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .expect("GP HTTP client")
}

async fn download(client: &reqwest::Client, url: String) -> Result<Vec<Elements>, DownloadError> {
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "text/csv")
        .header(reqwest::header::ACCEPT_ENCODING, "gzip")
        .send()
        .await
        .map_err(DownloadError::other)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(DownloadError::http(response.status()));
    }
    let encoding = response
        .headers()
        .get(reqwest::header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("identity")
        .to_owned();
    let bytes = response.bytes().await.map_err(DownloadError::other)?;
    decode_gp_csv(&encoding, &bytes)
}

fn decode_gp_csv(encoding: &str, bytes: &[u8]) -> Result<Vec<Elements>, DownloadError> {
    let body = match encoding {
        "gzip" => {
            let mut body = String::new();
            flate2::read::GzDecoder::new(bytes)
                .read_to_string(&mut body)
                .map_err(DownloadError::other)?;
            body
        }
        "identity" => String::from_utf8(bytes.to_vec()).map_err(DownloadError::other)?,
        _ => {
            return Err(DownloadError::other(format!(
                "Unsupported GP content encoding: {encoding}"
            )));
        }
    };
    parse_gp_csv(&body).map_err(DownloadError::other)
}

#[derive(Debug)]
struct Resolution {
    snapshot: Snapshot,
    warning: Option<String>,
}

struct Worker {
    disk: Option<GpCache>,
    snapshots: HashMap<String, Snapshot>,
    attempts: HashMap<String, DateTime<Utc>>,
    halt: Option<String>,
    expiration_days: i64,
    verbose: bool,
}

impl Worker {
    fn new(disk: Option<GpCache>, expiration_days: i64) -> Self {
        Self {
            disk,
            snapshots: HashMap::new(),
            attempts: HashMap::new(),
            halt: None,
            expiration_days,
            verbose: false,
        }
    }

    fn cached(&mut self, query: &Query) -> Option<Snapshot> {
        let key = query.key();
        if let Some(snapshot) = self.snapshots.get(&key) {
            return Some(snapshot.clone());
        }
        let disk = self.disk.as_ref()?;
        let gp = match disk.read(&key) {
            Ok(snapshot) => snapshot.filter(|s| query.valid_snapshot(s)),
            Err(e) => {
                eprintln!("[GP CACHE] {key}: {e}");
                None
            }
        };
        let snapshot = gp.or_else(|| {
            if let Query::Satellite(id) = query {
                match disk.read_legacy(*id) {
                    Ok(snapshot) => snapshot,
                    Err(e) => {
                        eprintln!("[GP CACHE] legacy {id}: {e}");
                        None
                    }
                }
            } else {
                None
            }
        })?;
        self.snapshots.insert(key, snapshot.clone());
        Some(snapshot)
    }

    fn store(&mut self, key: String, snapshot: Snapshot) {
        if let Some(ref disk) = self.disk
            && let Err(e) = disk.write(&key, &snapshot)
        {
            eprintln!("[GP CACHE] Unable to save {key}: {e}");
        }
        self.snapshots.insert(key, snapshot);
    }

    fn store_group_members(&mut self, snapshot: &Snapshot) {
        for e in &snapshot.elements {
            let query = Query::Satellite(e.norad_id as u32);
            // Never replace newer single-satellite data with an older group epoch.
            if self
                .cached(&query)
                .is_some_and(|s| s.elements[0].datetime > e.datetime)
            {
                continue;
            }
            self.store(
                query.key(),
                Snapshot {
                    cached_at: snapshot.cached_at,
                    elements: vec![e.clone()],
                },
            );
        }
    }

    fn last_attempt(&self, key: &str) -> Option<DateTime<Utc>> {
        self.attempts.get(key).copied().or_else(|| {
            self.disk
                .as_ref()
                .and_then(|disk| match disk.last_attempt(key) {
                    Ok(attempt) => attempt,
                    Err(e) => {
                        eprintln!("[GP CACHE] attempt {key}: {e}");
                        None
                    }
                })
        })
    }

    fn record_attempt(&mut self, key: &str, now: DateTime<Utc>) {
        self.attempts.insert(key.to_owned(), now);
        if let Some(disk) = &self.disk
            && let Err(e) = disk.record_attempt(key, now)
        {
            eprintln!("[GP CACHE] attempt {key}: {e}");
        }
    }

    async fn resolve<F, Fut>(
        &mut self,
        query: Query,
        now: DateTime<Utc>,
        fetch: F,
    ) -> Result<Resolution, String>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<Vec<Elements>, DownloadError>>,
    {
        if let Query::Satellite(id) = query
            && !(1..=999_999_999).contains(&id)
        {
            return Err("Invalid NORAD catalog ID (expected 1 to 9 digits).".to_owned());
        }
        let key = query.key();
        // Group requests are user-triggered and potentially large. Always log
        // their data source without requiring verbose per-satellite diagnostics.
        let log_source = self.verbose || matches!(query, Query::Group { .. });
        let cached = self.cached(&query);
        if let Some(ref snapshot) = cached {
            let fresh = snapshot.recent(now)
                || (matches!(query, Query::Satellite(_))
                    && snapshot.epoch_valid(now, self.expiration_days));
            if fresh {
                if log_source {
                    println!(
                        "[GP CACHE HIT] {key}: {} satellites, snapshot fetched at {}",
                        snapshot.elements.len(),
                        snapshot.cached_at.to_rfc3339()
                    );
                }
                let warning = (!snapshot.epoch_valid(now, self.expiration_days))
                    .then(|| "Using cached orbital data with an expired epoch.".to_owned());
                return Ok(Resolution {
                    snapshot: snapshot.clone(),
                    warning,
                });
            }
        }
        if self.verbose {
            println!(
                "[GP CACHE] {key}: {}",
                if cached.is_some() { "expired" } else { "miss" }
            );
        }
        // A single worker serializes requests. The in-memory and persistent attempt
        // timestamps also suppress repeated clicks and restart retries after a failure.
        let reason = if let Some(reason) = &self.halt {
            reason.clone()
        } else if self
            .last_attempt(&key)
            .is_some_and(|last| now.signed_duration_since(last) < Duration::hours(2))
        {
            "CelesTrak query already attempted within two hours; no repeat download.".to_owned()
        } else {
            self.record_attempt(&key, now);
            if log_source {
                println!("[GP NETWORK] {key}: requesting CelesTrak CSV");
            }
            match fetch(query.url()).await {
                Ok(elements) => {
                    let snapshot = Snapshot {
                        cached_at: now,
                        elements,
                    };
                    if query.valid_snapshot(&snapshot) {
                        self.store(key, snapshot.clone());
                        if matches!(query, Query::Group { .. }) {
                            self.store_group_members(&snapshot);
                        }
                        return Ok(Resolution {
                            snapshot,
                            warning: None,
                        });
                    }
                    "No matching GP data returned; keeping any prior snapshot.".to_owned()
                }
                Err(error) => {
                    if error.http_status {
                        self.halt = Some(error.message.clone());
                    }
                    error.message
                }
            }
        };
        if let Some(snapshot) = cached {
            if log_source {
                println!(
                    "[GP CACHE FALLBACK] {key}: {} satellites, snapshot fetched at {}",
                    snapshot.elements.len(),
                    snapshot.cached_at.to_rfc3339()
                );
            }
            Ok(Resolution {
                snapshot,
                warning: Some(format!("Using cached orbital data: {reason}")),
            })
        } else {
            Err(reason)
        }
    }
}

pub fn start_tle_worker(cache_config: crate::tle::types::TleCacheConfig) -> FetchChannels {
    let (cmd_tx, cmd_rx) = mpsc::channel::<FetchCommand>();
    let (res_tx, res_rx) = mpsc::channel::<FetchResultMsg>();
    thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async move {
            let client = http_client();
            let disk = if cache_config.enabled {
                match GpCache::new() {
                    Ok(cache) => Some(cache),
                    Err(e) => {
                        eprintln!("[GP CACHE] {e}; using session cache");
                        None
                    }
                }
            } else {
                None
            };
            let mut worker = Worker::new(disk, cache_config.expiration_days);
            worker.verbose = cache_config.verbose_logging;
            if cache_config.verbose_logging {
                println!(
                    "[GP CACHE] initialized (expiration={} days)",
                    cache_config.expiration_days
                );
            }
            while let Ok(cmd) = cmd_rx.recv() {
                let (query, group) = match cmd {
                    FetchCommand::Fetch(norad) => (Query::Satellite(norad), None),
                    FetchCommand::FetchGroup { group } => match Query::group(&group) {
                        Ok(query) => (query, Some(group)),
                        Err(e) => {
                            let _ = res_tx.send(FetchResultMsg::GroupFailure {
                                group,
                                error: e.to_string(),
                            });
                            continue;
                        }
                    },
                };
                let result = worker
                    .resolve(query.clone(), Utc::now(), |url| download(&client, url))
                    .await;
                match result {
                    Ok(Resolution { snapshot, warning }) => {
                        if let Some(ref warning) = warning {
                            eprintln!("[GP] {warning}");
                        }
                        let count = snapshot.elements.len();
                        for mut elements in snapshot.elements {
                            if group.is_some()
                                && let Some(newer) =
                                    worker.cached(&Query::Satellite(elements.norad_id as u32))
                                && newer.elements[0].datetime > elements.datetime
                            {
                                elements = newer
                                    .elements
                                    .into_iter()
                                    .next()
                                    .expect("single-satellite snapshot");
                            }
                            let _ = res_tx.send(FetchResultMsg::Success {
                                norad: elements.norad_id as u32,
                                elements,
                                group: group.clone(),
                                warning: if group.is_none() {
                                    warning.clone()
                                } else {
                                    None
                                },
                            });
                        }
                        if let Some(group) = group {
                            let _ = res_tx.send(FetchResultMsg::GroupDone {
                                group,
                                count,
                                warning,
                            });
                        }
                    }
                    Err(error) => {
                        eprintln!("[GP] {error}");
                        let message = match (query, group) {
                            (_, Some(group)) => FetchResultMsg::GroupFailure { group, error },
                            (Query::Satellite(norad), None) => {
                                FetchResultMsg::Failure { norad, error }
                            }
                            _ => continue,
                        };
                        let _ = res_tx.send(message);
                    }
                }
            }
        });
    });
    FetchChannels {
        cmd_tx,
        res_rx: Arc::new(Mutex::new(res_rx)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tle::parser::tests::CSV;
    use std::{cell::Cell, fs};

    fn group() -> Query {
        Query::group("https://celestrak.org/NORAD/elements/gp.php?GROUP=starlink&FORMAT=CSV")
            .unwrap()
    }

    fn temp_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "bevyearth-gp-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ))
    }

    #[test]
    fn compressed_and_plain_csv_decode_identically() {
        use std::io::Write;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(CSV.as_bytes()).unwrap();
        let compressed = encoder.finish().unwrap();
        assert_eq!(
            decode_gp_csv("gzip", &compressed).unwrap(),
            decode_gp_csv("identity", CSV.as_bytes()).unwrap()
        );
        assert!(decode_gp_csv("gzip", b"malformed gzip").is_err());
    }

    #[tokio::test]
    async fn repeated_group_loads_and_http_403_use_last_good_snapshot() {
        let dir = temp_dir();
        let now = Utc::now();
        let calls = Cell::new(0);
        let mut worker = Worker::new(Some(GpCache::new_in_dir(dir.clone()).unwrap()), 7);
        let fetch = |_| {
            calls.set(calls.get() + 1);
            std::future::ready(Ok(parse_gp_csv(CSV).unwrap()))
        };
        let first = worker.resolve(group(), now, fetch).await.unwrap();
        assert_eq!(first.snapshot.elements.len(), 2);
        worker
            .resolve(group(), now + Duration::minutes(30), fetch)
            .await
            .unwrap();
        assert_eq!(calls.get(), 1);
        // A new worker simulates a restart; group snapshot and single members survive.
        let mut worker = Worker::new(Some(GpCache::new_in_dir(dir.clone()).unwrap()), 7);
        worker
            .resolve(group(), now + Duration::hours(1), fetch)
            .await
            .unwrap();
        worker
            .resolve(Query::Satellite(101605), now + Duration::hours(1), fetch)
            .await
            .unwrap();
        assert_eq!(calls.get(), 1);
        let deny = |_| {
            calls.set(calls.get() + 1);
            std::future::ready(Err(DownloadError::http(reqwest::StatusCode::FORBIDDEN)))
        };
        let fallback = worker
            .resolve(group(), now + Duration::hours(3), deny)
            .await
            .unwrap();
        assert_eq!(fallback.snapshot.elements, first.snapshot.elements);
        assert!(fallback.warning.unwrap().contains("403"));
        worker
            .resolve(group(), now + Duration::hours(4), fetch)
            .await
            .unwrap();
        assert!(
            worker
                .resolve(Query::Satellite(111111), now + Duration::hours(4), fetch)
                .await
                .is_err()
        );
        assert_eq!(calls.get(), 2);
        let mut worker = Worker::new(Some(GpCache::new_in_dir(dir.clone()).unwrap()), 7);
        worker
            .resolve(group(), now + Duration::hours(4), fetch)
            .await
            .unwrap();
        assert_eq!(calls.get(), 2, "failed attempt persisted across restart");
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn empty_response_preserves_group_and_single_validates_id() {
        let now = Utc::now();
        let mut worker = Worker::new(None, 7);
        let fetch = |_| std::future::ready(Ok(parse_gp_csv(CSV).unwrap()));
        let first = worker.resolve(group(), now, fetch).await.unwrap();
        let empty = |_| std::future::ready(Ok(Vec::new()));
        let last = worker
            .resolve(group(), now + Duration::hours(3), empty)
            .await
            .unwrap();
        assert_eq!(first.snapshot.elements, last.snapshot.elements);
        assert!(last.warning.unwrap().contains("No matching"));
        assert!(
            worker
                .resolve(Query::Satellite(111111), now, fetch)
                .await
                .is_err()
        );
        let one = |_| std::future::ready(Ok(vec![parse_gp_csv(CSV).unwrap().remove(1)]));
        let six = worker
            .resolve(Query::Satellite(101605), now + Duration::hours(3), one)
            .await
            .unwrap();
        assert_eq!(six.snapshot.elements[0].norad_id, 101605);
        assert!(
            Query::Satellite(101605)
                .url()
                .ends_with("CATNR=101605&FORMAT=CSV")
        );
    }

    #[tokio::test]
    async fn recent_single_epoch_and_bad_id_avoid_network() {
        let elements = parse_gp_csv(CSV).unwrap().remove(1);
        let now = elements.datetime.and_utc() + Duration::days(1);
        let mut worker = Worker::new(None, 7);
        let calls = Cell::new(0);
        let fetch = |_| {
            calls.set(calls.get() + 1);
            std::future::ready(Ok(vec![elements.clone()]))
        };
        worker
            .resolve(Query::Satellite(101605), now, fetch)
            .await
            .unwrap();
        worker
            .resolve(Query::Satellite(101605), now + Duration::days(3), fetch)
            .await
            .unwrap();
        assert_eq!(calls.get(), 1);
        assert!(
            worker
                .resolve(Query::Satellite(0), now, fetch)
                .await
                .is_err()
        );
        assert!(
            worker
                .resolve(Query::Satellite(1_000_000_000), now, fetch)
                .await
                .is_err()
        );
        assert_eq!(calls.get(), 1);
        worker
            .resolve(Query::Satellite(101605), now + Duration::days(8), fetch)
            .await
            .unwrap();
        assert_eq!(calls.get(), 2);
    }

    #[tokio::test]
    async fn legacy_tle_is_read_and_used_when_offline() {
        let dir = temp_dir();
        let cache = GpCache::new_in_dir(dir.clone()).unwrap();
        let legacy = serde_json::json!({
            "norad": 25544, "name": "ISS (ZARYA)",
            "line1": "1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927",
            "line2": "2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537",
            "epoch_utc": "2008-09-20T12:25:40Z", "cached_at": "2020-01-01T00:00:00Z"
        });
        fs::write(dir.join("25544.json"), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let mut worker = Worker::new(Some(cache), 7);
        let result = worker
            .resolve(Query::Satellite(25544), Utc::now(), |_| {
                std::future::ready(Err(DownloadError::other("offline")))
            })
            .await
            .unwrap();
        assert_eq!(result.snapshot.elements[0].norad_id, 25544);
        assert_eq!(
            result.snapshot.elements[0].datetime.date().to_string(),
            "2008-09-20"
        );
        assert!(result.warning.unwrap().contains("offline"));
        assert!(dir.join("25544.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
