use crate::database::{Database, DownloadRecord};
use crate::downloader::{probe_url_with_headers, run_download_with_headers, DownloadProgressEvent, RequestHeaders};
use crate::network::{build_bound_http_client, NetworkManager, DEFAULT_STALL_TIMEOUT};
use anyhow::{bail, Result};
use chrono::Utc;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub struct DownloadScheduler {
    db: Arc<Database>,
    network: Arc<NetworkManager>,
    default_dir: Mutex<PathBuf>,
    max_conns_per_adapter: Mutex<usize>,
    active_tokens: Mutex<HashMap<String, CancellationToken>>,
}

impl DownloadScheduler {
    pub fn new(db: Arc<Database>, network: Arc<NetworkManager>, default_dir: PathBuf) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&default_dir);
        Arc::new(Self {
            db,
            network,
            default_dir: Mutex::new(default_dir),
            max_conns_per_adapter: Mutex::new(2),
            active_tokens: Mutex::new(HashMap::new()),
        })
    }

    pub fn set_default_dir(&self, dir: PathBuf) -> Result<()> {
        std::fs::create_dir_all(&dir)?;
        *self.default_dir.lock() = dir.clone();
        self.db.set_setting("download_dir", &dir.to_string_lossy())?;
        Ok(())
    }

    pub fn get_default_dir(&self) -> PathBuf {
        self.default_dir.lock().clone()
    }

    pub fn set_conns_per_adapter(&self, count: usize) {
        *self.max_conns_per_adapter.lock() = count.clamp(1, 4);
    }

    pub async fn enqueue_direct(
        self: &Arc<Self>,
        url: String,
        custom_filename: Option<String>,
        save_dir: Option<PathBuf>,
        priority: i32,
        on_event: Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>,
    ) -> Result<DownloadRecord> {
        self.enqueue_direct_with_headers(
            url,
            custom_filename,
            save_dir,
            priority,
            "direct".into(),
            RequestHeaders::default(),
            on_event,
        )
        .await
    }

    pub async fn enqueue_direct_with_headers(
        self: &Arc<Self>,
        url: String,
        custom_filename: Option<String>,
        save_dir: Option<PathBuf>,
        priority: i32,
        category: String,
        req_headers: RequestHeaders,
        on_event: Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>,
    ) -> Result<DownloadRecord> {
        let clean_url = url.trim().to_string();
        if self.db.has_active_url(&clean_url)? {
            bail!("This URL is already queued or downloading");
        }

        let _ = self.network.refresh();
        let adapters = self.network.active_download_adapters();
        let probe_ip = adapters.first().and_then(|a| a.ip.parse().ok());
        let probe_client = build_bound_http_client(probe_ip, DEFAULT_STALL_TIMEOUT)?;
        let probe = probe_url_with_headers(&clean_url, &probe_client, &req_headers).await?;

        let filename = custom_filename
            .filter(|s| !s.trim().is_empty())
            .map(|s| crate::downloader::sanitize_filename(&s))
            .unwrap_or_else(|| probe.suggested_filename.clone());

        let dir = save_dir.unwrap_or_else(|| self.default_dir.lock().clone());
        let save_path = dir.join(&filename);
        let now = Utc::now().timestamp();
        let id = uuid::Uuid::new_v4().to_string();
        let headers_json = serde_json::to_string(&req_headers).ok();

        let rec = DownloadRecord {
            id: id.clone(),
            url: probe.url.clone(),
            filename,
            save_path: save_path.to_string_lossy().into_owned(),
            category,
            status: "downloading".into(),
            priority: priority.clamp(1, 3),
            total_bytes: probe.total_bytes,
            downloaded_bytes: 0,
            speed_bps: 0,
            supports_ranges: probe.supports_ranges,
            adapters_used: "[]".into(),
            sha256: None,
            error: None,
            headers_json,
            created_at: now,
            updated_at: now,
        };
        self.db.upsert_download(&rec)?;

        self.spawn_worker(rec.clone(), probe, req_headers, on_event);
        Ok(rec)
    }

    fn spawn_worker(
        self: &Arc<Self>,
        rec: DownloadRecord,
        probe: crate::downloader::ProbeResult,
        req_headers: RequestHeaders,
        on_event: Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>,
    ) {
        let cancel = CancellationToken::new();
        self.active_tokens.lock().insert(rec.id.clone(), cancel.clone());

        let this = self.clone();
        let id = rec.id.clone();
        let save_path = PathBuf::from(&rec.save_path);
        let adapters = this.network.active_download_adapters();
        let conns = *this.max_conns_per_adapter.lock();

        tauri::async_runtime::spawn(async move {
            let db_progress = this.db.clone();
            let ev_cb = on_event.clone();
            let mut rec_mut = rec.clone();

            let result = run_download_with_headers(
                id.clone(),
                probe,
                save_path,
                adapters,
                conns,
                req_headers,
                cancel.clone(),
                move |ev| {
                    rec_mut.downloaded_bytes = ev.downloaded_bytes;
                    rec_mut.speed_bps = ev.speed_bps;
                    rec_mut.adapters_used = serde_json::to_string(&ev.adapters_used).unwrap_or_else(|_| "[]".into());
                    rec_mut.updated_at = Utc::now().timestamp();
                    let _ = db_progress.upsert_download(&rec_mut);
                    ev_cb(ev);
                },
            )
            .await;

            this.active_tokens.lock().remove(&id);

            if let Ok(Some(mut latest)) = this.db.get_download(&id) {
                match result {
                    Ok((sha, used)) => {
                        latest.status = "completed".into();
                        latest.downloaded_bytes = latest.total_bytes.max(latest.downloaded_bytes);
                        latest.speed_bps = 0;
                        latest.sha256 = Some(sha);
                        latest.adapters_used = serde_json::to_string(&used).unwrap_or_else(|_| "[]".into());
                        latest.error = None;
                    }
                    Err(e) if e.to_string() == "paused" || cancel.is_cancelled() => {
                        latest.status = "paused".into();
                        latest.speed_bps = 0;
                    }
                    Err(e) => {
                        latest.status = "failed".into();
                        latest.speed_bps = 0;
                        latest.error = Some(e.to_string());
                    }
                }
                latest.updated_at = Utc::now().timestamp();
                let _ = this.db.upsert_download(&latest);
                on_event(DownloadProgressEvent {
                    id: latest.id.clone(),
                    downloaded_bytes: latest.downloaded_bytes,
                    total_bytes: latest.total_bytes,
                    speed_bps: latest.speed_bps,
                    eta_seconds: None,
                    adapters_used: serde_json::from_str(&latest.adapters_used).unwrap_or_default(),
                    status: latest.status,
                    error: latest.error,
                });
            }
        });
    }

    pub fn pause(&self, id: &str) -> Result<()> {
        if let Some(tok) = self.active_tokens.lock().remove(id) {
            tok.cancel();
        }
        if let Some(mut rec) = self.db.get_download(id)? {
            rec.status = "paused".into();
            rec.speed_bps = 0;
            rec.updated_at = Utc::now().timestamp();
            self.db.upsert_download(&rec)?;
        }
        Ok(())
    }

    pub async fn resume(
        self: &Arc<Self>,
        id: &str,
        on_event: Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>,
    ) -> Result<()> {
        let Some(mut rec) = self.db.get_download(id)? else {
            bail!("Download not found");
        };
        if rec.status == "downloading" {
            return Ok(());
        }
        let _ = self.network.refresh();
        let adapters = self.network.active_download_adapters();
        let probe_ip = adapters.first().and_then(|a| a.ip.parse().ok());
        let client = build_bound_http_client(probe_ip, DEFAULT_STALL_TIMEOUT)?;
        let req_headers: RequestHeaders = rec
            .headers_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let probe = probe_url_with_headers(&rec.url, &client, &req_headers).await?;
        rec.status = "downloading".into();
        rec.error = None;
        rec.updated_at = Utc::now().timestamp();
        self.db.upsert_download(&rec)?;
        self.spawn_worker(rec, probe, req_headers, on_event);
        Ok(())
    }
}
