use crate::network::{build_bound_http_client, NetworkAdapterInfo, DEFAULT_STALL_TIMEOUT};
use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use parking_lot::Mutex;
use reqwest::{header, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

pub const MIN_BLOCK_SIZE: u64 = 1024 * 1024; // 1 MiB
pub const MAX_BLOCKS: u64 = 8192;
pub const PIECE_TARGET_SECS: f64 = 4.0;
pub const MIN_PIECE_BLOCKS: u64 = 4;
pub const MAX_PIECE_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_CHUNK_ATTEMPTS: u32 = 5;
pub const MAX_CONSECUTIVE_ADAPTER_FAILURES: u32 = 3;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestHeaders {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
}

const DEFAULT_BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

fn apply_request_headers(
    mut req: reqwest::RequestBuilder,
    hdrs: &RequestHeaders,
) -> reqwest::RequestBuilder {
    if let Some(auth) = hdrs.authorization.as_deref().filter(|s| !s.is_empty()) {
        req = req.header(header::AUTHORIZATION, auth);
    }
    if let Some(cookie) = hdrs.cookie.as_deref().filter(|s| !s.is_empty()) {
        req = req.header(header::COOKIE, cookie);
    }
    if let Some(referer) = hdrs.referer.as_deref().filter(|s| !s.is_empty()) {
        req = req.header(header::REFERER, referer);
    }
    let ua = hdrs
        .user_agent
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_BROWSER_UA);
    req = req.header(header::USER_AGENT, ua);
    req
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeResult {
    pub url: String,
    pub total_bytes: u64,
    pub supports_ranges: bool,
    pub suggested_filename: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeSidecar {
    pub url: String,
    pub total_bytes: u64,
    pub block_size: u64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub completed_blocks: Vec<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgressEvent {
    pub id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub eta_seconds: Option<u64>,
    pub adapters_used: Vec<String>,
    pub status: String,
    pub error: Option<String>,
}

pub fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "download.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

fn decode_percent(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn filename_from_url(url: &str, content_disposition: Option<&str>) -> String {
    if let Some(cd) = content_disposition {
        for part in cd.split(';') {
            let p = part.trim();
            if let Some(rest) = p.strip_prefix("filename=").or_else(|| p.strip_prefix("FILENAME=")) {
                let unquoted = rest.trim_matches('"').trim_matches('\'');
                if !unquoted.is_empty() {
                    return sanitize_filename(&decode_percent(unquoted));
                }
            }
        }
    }
    if let Ok(parsed) = url::Url::parse(url) {
        if let Some(frag) = parsed.fragment() {
            for part in frag.split('&') {
                if let Some(val) = part.strip_prefix("download=").or_else(|| part.strip_prefix("DOWNLOAD=")) {
                    let decoded = decode_percent(val);
                    if !decoded.trim().is_empty() {
                        return sanitize_filename(&decoded);
                    }
                }
            }
        }
        if let Some(seg) = parsed.path_segments().and_then(|mut s| s.rfind(|x| !x.is_empty())) {
            return sanitize_filename(&decode_percent(seg));
        }
    }
    "download.bin".to_string()
}

pub fn block_size_for(total_bytes: u64) -> u64 {
    if total_bytes == 0 {
        return MIN_BLOCK_SIZE;
    }
    let min_needed = total_bytes.div_ceil(MAX_BLOCKS);
    min_needed.max(MIN_BLOCK_SIZE).next_power_of_two()
}

pub async fn probe_url(url: &str, client: &reqwest::Client) -> Result<ProbeResult> {
    probe_url_with_headers(url, client, &RequestHeaders::default()).await
}

pub async fn probe_url_with_headers(
    url: &str,
    client: &reqwest::Client,
    headers: &RequestHeaders,
) -> Result<ProbeResult> {
    let parsed = url::Url::parse(url).context("Invalid download URL")?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => bail!("Unsupported URL scheme '{}'; HTTP/HTTPS required for direct engine", other),
    }

    // Try a ranged GET 0-0 first so we reliably detect real 206 Partial Content support.
    let req = apply_request_headers(
        client.get(url).header(header::RANGE, "bytes=0-0"),
        headers,
    );
    let mut resp = req
        .send()
        .await
        .context("Failed to connect to remote server")?;

    // Some streaming/CDN servers reject Range: bytes=0-0 with 400/403/405/416/501; fallback to plain GET.
    if matches!(
        resp.status(),
        StatusCode::BAD_REQUEST
            | StatusCode::FORBIDDEN
            | StatusCode::METHOD_NOT_ALLOWED
            | StatusCode::RANGE_NOT_SATISFIABLE
            | StatusCode::NOT_IMPLEMENTED
    ) {
        resp = apply_request_headers(client.get(url), headers)
            .send()
            .await
            .context("Failed to connect to remote server")?;
    }

    let status = resp.status();
    if status.as_u16() == 509 {
        bail!("Server returned HTTP 509 (Bandwidth/connection limit exceeded or expired stream token)");
    }
    if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
        bail!("Server returned HTTP {}", status);
    }

    let cd = resp
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok());
    let suggested_filename = if cd.is_none() && url.contains("#download=") {
        filename_from_url(url, None)
    } else {
        filename_from_url(resp.url().as_str(), cd)
    };
    let etag = resp
        .headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let last_modified = resp
        .headers()
        .get(header::LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(String::from);

    let (total_bytes, supports_ranges) = if status == StatusCode::PARTIAL_CONTENT {
        let cr = resp
            .headers()
            .get(header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let total = cr
            .split('/')
            .nth(1)
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        (total, total > 0)
    } else {
        let len = resp.content_length().unwrap_or(0);
        (len, false)
    };

    Ok(ProbeResult {
        url: resp.url().to_string(),
        total_bytes,
        supports_ranges,
        suggested_filename,
        etag,
        last_modified,
    })
}

pub fn sidecar_path_for(part_path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.mx.resume", part_path.display()))
}

struct BlockScheduler {
    total_bytes: u64,
    block_size: u64,
    total_blocks: u64,
    completed: HashSet<u64>,
    in_flight: HashMap<u64, u64>, // start_block -> end_block (exclusive)
    attempts: HashMap<u64, u32>,
    next_unassigned: u64,
}

impl BlockScheduler {
    fn new(total_bytes: u64, block_size: u64, completed: HashSet<u64>) -> Self {
        let total_blocks = total_bytes.div_ceil(block_size);
        Self {
            total_bytes,
            block_size,
            total_blocks,
            completed,
            in_flight: HashMap::new(),
            attempts: HashMap::new(),
            next_unassigned: 0,
        }
    }

    fn completed_bytes(&self) -> u64 {
        let mut bytes = 0u64;
        for &b in &self.completed {
            let start = b * self.block_size;
            let end = ((b + 1) * self.block_size).min(self.total_bytes);
            bytes += end.saturating_sub(start);
        }
        bytes
    }

    fn is_done(&self) -> bool {
        self.completed.len() as u64 >= self.total_blocks
    }

    fn lease_range(&mut self, adapter_rate_bps: Option<f64>) -> Option<(u64, u64, u64)> {
        while self.next_unassigned < self.total_blocks && self.completed.contains(&self.next_unassigned) {
            self.next_unassigned += 1;
        }
        if self.next_unassigned >= self.total_blocks {
            // Find any failed/uncompleted block not currently in flight
            for b in 0..self.total_blocks {
                if !self.completed.contains(&b) && !self.in_flight.values().any(|&end| b < end) {
                    let in_any = self.in_flight.iter().any(|(&s, &e)| b >= s && b < e);
                    if !in_any && self.attempts.get(&b).copied().unwrap_or(0) < MAX_CHUNK_ATTEMPTS {
                        let start_byte = b * self.block_size;
                        let end_byte = ((b + 1) * self.block_size).min(self.total_bytes) - 1;
                        self.in_flight.insert(b, b + 1);
                        return Some((b, start_byte, end_byte));
                    }
                }
            }
            return None;
        }

        let target_bytes = match adapter_rate_bps {
            Some(r) if r > 0.0 => ((r / 8.0) * PIECE_TARGET_SECS) as u64,
            _ => self.block_size * MIN_PIECE_BLOCKS,
        }
        .clamp(self.block_size * MIN_PIECE_BLOCKS, MAX_PIECE_BYTES);

        let want_blocks = (target_bytes / self.block_size).max(1);
        let start_b = self.next_unassigned;
        let mut end_b = start_b;
        while end_b < self.total_blocks
            && (end_b - start_b) < want_blocks
            && !self.completed.contains(&end_b)
        {
            end_b += 1;
        }
        self.next_unassigned = end_b;
        self.in_flight.insert(start_b, end_b);

        let start_byte = start_b * self.block_size;
        let end_byte = (end_b * self.block_size).min(self.total_bytes) - 1;
        Some((start_b, start_byte, end_byte))
    }

    fn mark_blocks_done(&mut self, lease_start: u64, lease_end: u64) {
        self.in_flight.remove(&lease_start);
        for b in lease_start..lease_end {
            self.completed.insert(b);
        }
    }

    fn mark_failed(&mut self, lease_start: u64) -> bool {
        self.in_flight.remove(&lease_start);
        let cnt = self.attempts.entry(lease_start).or_insert(0);
        *cnt += 1;
        *cnt < MAX_CHUNK_ATTEMPTS
    }
}

pub fn compute_sha256(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub async fn run_download<F>(
    id: String,
    probe: ProbeResult,
    save_path: PathBuf,
    adapters: Vec<NetworkAdapterInfo>,
    max_conns_per_adapter: usize,
    cancel: CancellationToken,
    on_progress: F,
) -> Result<(String, Vec<String>)>
where
    F: FnMut(DownloadProgressEvent) + Send + 'static,
{
    run_download_with_headers(
        id,
        probe,
        save_path,
        adapters,
        max_conns_per_adapter,
        RequestHeaders::default(),
        cancel,
        on_progress,
    )
    .await
}

pub async fn run_download_with_headers<F>(
    id: String,
    probe: ProbeResult,
    save_path: PathBuf,
    adapters: Vec<NetworkAdapterInfo>,
    max_conns_per_adapter: usize,
    req_headers: RequestHeaders,
    cancel: CancellationToken,
    mut on_progress: F,
) -> Result<(String, Vec<String>)>
where
    F: FnMut(DownloadProgressEvent) + Send + 'static,
{
    if let Some(parent) = save_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let part_path = PathBuf::from(format!("{}.mxpart", save_path.display()));
    let sidecar_path = sidecar_path_for(&part_path);

    let usable_adapters: Vec<NetworkAdapterInfo> = if adapters.is_empty() {
        vec![]
    } else {
        adapters
    };

    if !probe.supports_ranges || probe.total_bytes == 0 || usable_adapters.is_empty() {
        // Single-stream fallback on fastest available adapter (or OS default)
        let selected = usable_adapters.first().cloned();
        let local_ip = selected.as_ref().and_then(|a| a.ip.parse::<IpAddr>().ok());
        let adapter_label = selected
            .as_ref()
            .map(|a| vec![a.name.clone()])
            .unwrap_or_else(|| vec!["System Default".to_string()]);
        let client = build_bound_http_client(local_ip, DEFAULT_STALL_TIMEOUT)?;
        let resp = apply_request_headers(client.get(&probe.url), &req_headers).send().await?;
        if !resp.status().is_success() {
            bail!("HTTP {}", resp.status());
        }
        let total = probe.total_bytes.max(resp.content_length().unwrap_or(0));
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&part_path)?;
        let mut stream = resp.bytes_stream();
        let mut downloaded = 0u64;
        let start_t = Instant::now();
        let mut last_emit = Instant::now();

        while let Some(chunk_res) = tokio::select! {
            _ = cancel.cancelled() => {
                return Err(anyhow!("paused"));
            }
            next = stream.next() => next,
        } {
            let chunk = chunk_res?;
            file.write_all(&chunk)?;
            downloaded += chunk.len() as u64;
            if last_emit.elapsed() >= Duration::from_millis(250) {
                let elapsed = start_t.elapsed().as_secs_f64().max(0.1);
                let speed_bps = ((downloaded as f64 * 8.0) / elapsed) as u64;
                let eta = if total > downloaded && speed_bps > 0 {
                    Some(((total - downloaded) * 8) / speed_bps)
                } else {
                    None
                };
                on_progress(DownloadProgressEvent {
                    id: id.clone(),
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                    speed_bps,
                    eta_seconds: eta,
                    adapters_used: adapter_label.clone(),
                    status: "downloading".into(),
                    error: None,
                });
                last_emit = Instant::now();
            }
        }
        file.flush()?;
        drop(file);
        if save_path.exists() {
            let _ = fs::remove_file(&save_path);
        }
        fs::rename(&part_path, &save_path)?;
        let hash = compute_sha256(&save_path)?;
        return Ok((hash, adapter_label));
    }

    // Multi-adapter Range download
    let block_size = block_size_for(probe.total_bytes);
    let mut initial_completed = HashSet::new();
    if sidecar_path.exists() && part_path.exists() {
        if let Ok(raw) = fs::read_to_string(&sidecar_path) {
            if let Ok(sc) = serde_json::from_str::<ResumeSidecar>(&raw) {
                if sc.url == probe.url
                    && sc.total_bytes == probe.total_bytes
                    && sc.block_size == block_size
                    && sc.etag == probe.etag
                {
                    initial_completed.extend(sc.completed_blocks);
                }
            }
        }
    }

    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&part_path)?;
    file.set_len(probe.total_bytes)?;
    let shared_file = Arc::new(Mutex::new(file));

    let scheduler = Arc::new(Mutex::new(BlockScheduler::new(
        probe.total_bytes,
        block_size,
        initial_completed,
    )));
    let initial_bytes = scheduler.lock().completed_bytes();
    let total_downloaded = Arc::new(AtomicU64::new(initial_bytes));
    let failed_flag = Arc::new(AtomicBool::new(false));
    let adapters_used_set = Arc::new(Mutex::new(HashSet::<String>::new()));

    let mut join_set = JoinSet::new();
    let per_adapter = max_conns_per_adapter.clamp(1, 4);

    for adapter in usable_adapters {
        let local_ip = adapter.ip.parse::<IpAddr>().ok();
        let client = match build_bound_http_client(local_ip, DEFAULT_STALL_TIMEOUT) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let consecutive_failures = Arc::new(std::sync::atomic::AtomicU32::new(0));

        for _ in 0..per_adapter {
            let sched = scheduler.clone();
            let file_ref = shared_file.clone();
            let dl_counter = total_downloaded.clone();
            let fail_ref = failed_flag.clone();
            let used_set = adapters_used_set.clone();
            let fail_streak = consecutive_failures.clone();
            let url = probe.url.clone();
            let c_tok = cancel.clone();
            let cli = client.clone();
            let adapter_name = adapter.name.clone();
            let total_bytes = probe.total_bytes;
            let hdrs = req_headers.clone();

            join_set.spawn(async move {
                let mut est_rate: Option<f64> = None;
                loop {
                    if c_tok.is_cancelled() || fail_ref.load(Ordering::Relaxed) {
                        break;
                    }
                    if fail_streak.load(Ordering::Relaxed) >= MAX_CONSECUTIVE_ADAPTER_FAILURES {
                        break;
                    }

                    let lease = { sched.lock().lease_range(est_rate) };
                    let Some((start_block, start_byte, end_byte)) = lease else {
                        break;
                    };
                    let end_block = ((end_byte + 1).div_ceil(block_size)).min(total_bytes.div_ceil(block_size));
                    let range_hdr = format!("bytes={}-{}", start_byte, end_byte);
                    let req_start = Instant::now();

                    let res = tokio::select! {
                        _ = c_tok.cancelled() => break,
                        r = apply_request_headers(cli.get(&url).header(header::RANGE, &range_hdr), &hdrs).send() => r,
                    };

                    let resp = match res {
                        Ok(r) if r.status() == StatusCode::PARTIAL_CONTENT || r.status().is_success() => r,
                        _ => {
                            fail_streak.fetch_add(1, Ordering::Relaxed);
                            if !sched.lock().mark_failed(start_block) {
                                fail_ref.store(true, Ordering::Relaxed);
                            }
                            tokio::time::sleep(Duration::from_millis(500)).await;
                            continue;
                        }
                    };

                    used_set.lock().insert(adapter_name.clone());
                    let mut stream = resp.bytes_stream();
                    let mut offset = start_byte;
                    let mut chunk_ok = true;

                    while let Some(item) = tokio::select! {
                        _ = c_tok.cancelled() => { chunk_ok = false; None },
                        it = stream.next() => it,
                    } {
                        match item {
                            Ok(bytes) => {
                                let write_len = (bytes.len() as u64).min((end_byte + 1).saturating_sub(offset));
                                if write_len > 0 {
                                    let mut f = file_ref.lock();
                                    if f.seek(SeekFrom::Start(offset)).is_err()
                                        || f.write_all(&bytes[..write_len as usize]).is_err()
                                    {
                                        chunk_ok = false;
                                        break;
                                    }
                                    offset += write_len;
                                    dl_counter.fetch_add(write_len, Ordering::Relaxed);
                                }
                            }
                            Err(_) => {
                                chunk_ok = false;
                                break;
                            }
                        }
                    }

                    if chunk_ok && offset > end_byte {
                        fail_streak.store(0, Ordering::Relaxed);
                        let dt = req_start.elapsed().as_secs_f64().max(0.05);
                        let bytes_got = (end_byte - start_byte + 1) as f64;
                        est_rate = Some((bytes_got * 8.0) / dt);
                        sched.lock().mark_blocks_done(start_block, end_block);
                    } else {
                        if !c_tok.is_cancelled() {
                            fail_streak.fetch_add(1, Ordering::Relaxed);
                            if !sched.lock().mark_failed(start_block) {
                                fail_ref.store(true, Ordering::Relaxed);
                            }
                        }
                        if c_tok.is_cancelled() {
                            break;
                        }
                    }
                }
            });
        }
    }

    // Progress & sidecar persistence loop
    let mut last_bytes = initial_bytes;
    let mut last_tick = Instant::now();
    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                join_set.abort_all();
                let completed_blocks: Vec<u64> = scheduler.lock().completed.iter().copied().collect();
                let sc = ResumeSidecar {
                    url: probe.url.clone(),
                    total_bytes: probe.total_bytes,
                    block_size,
                    etag: probe.etag.clone(),
                    last_modified: probe.last_modified.clone(),
                    completed_blocks,
                };
                if let Ok(json) = serde_json::to_string(&sc) {
                    let _ = fs::write(&sidecar_path, json);
                }
                return Err(anyhow!("paused"));
            }
            res = join_set.join_next() => {
                if res.is_none() {
                    break;
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(300)) => {
                let now = Instant::now();
                let dt = now.duration_since(last_tick).as_secs_f64().max(0.1);
                let cur = total_downloaded.load(Ordering::Relaxed).min(probe.total_bytes);
                let delta = cur.saturating_sub(last_bytes);
                let speed_bps = ((delta as f64 * 8.0) / dt) as u64;
                last_bytes = cur;
                last_tick = now;

                let eta = if probe.total_bytes > cur && speed_bps > 0 {
                    Some(((probe.total_bytes - cur) * 8) / speed_bps)
                } else {
                    None
                };
                let used: Vec<String> = adapters_used_set.lock().iter().cloned().collect();
                on_progress(DownloadProgressEvent {
                    id: id.clone(),
                    downloaded_bytes: cur,
                    total_bytes: probe.total_bytes,
                    speed_bps,
                    eta_seconds: eta,
                    adapters_used: used,
                    status: "downloading".into(),
                    error: None,
                });
            }
        }
    }

    shared_file.lock().flush()?;
    drop(shared_file);

    let done = scheduler.lock().is_done();
    if !done || failed_flag.load(Ordering::Relaxed) {
        let completed_blocks: Vec<u64> = scheduler.lock().completed.iter().copied().collect();
        let sc = ResumeSidecar {
            url: probe.url.clone(),
            total_bytes: probe.total_bytes,
            block_size,
            etag: probe.etag.clone(),
            last_modified: probe.last_modified.clone(),
            completed_blocks,
        };
        if let Ok(json) = serde_json::to_string(&sc) {
            let _ = fs::write(&sidecar_path, json);
        }
        bail!("Download incomplete after retries");
    }

    let _ = fs::remove_file(&sidecar_path);
    if save_path.exists() {
        let _ = fs::remove_file(&save_path);
    }
    fs::rename(&part_path, &save_path)?;
    let hash = compute_sha256(&save_path)?;
    let used: Vec<String> = adapters_used_set.lock().iter().cloned().collect();
    Ok((hash, used))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        extract::Request,
        http::{header, StatusCode},
        response::IntoResponse,
        routing::get,
        Router,
    };

    #[tokio::test]
    async fn test_multi_chunk_range_download_and_sha256_integrity() {
        // 3.2 MiB deterministic payload (spans 4 x 1 MiB blocks)
        let payload: Vec<u8> = (0..(3 * 1024 * 1024 + 200_000))
            .map(|i| ((i * 31 + 7) % 251) as u8)
            .collect();
        let expected_hash = hex::encode(Sha256::digest(&payload));
        let shared = Arc::new(payload);

        let app = Router::new().route(
            "/test.bin",
            get({
                let data = shared.clone();
                move |req: Request| {
                    let data = data.clone();
                    async move {
                        let total = data.len();
                        if let Some(rng) = req.headers().get(header::RANGE).and_then(|v| v.to_str().ok()) {
                            if let Some(spec) = rng.strip_prefix("bytes=") {
                                let parts: Vec<&str> = spec.split('-').collect();
                                if parts.len() == 2 {
                                    let start = parts[0].parse::<usize>().unwrap_or(0);
                                    let end = parts[1].parse::<usize>().unwrap_or(total - 1).min(total - 1);
                                    let slice = data[start..=end].to_vec();
                                    return (
                                        StatusCode::PARTIAL_CONTENT,
                                        [
                                            (header::CONTENT_RANGE, format!("bytes {}-{}/{}", start, end, total)),
                                            (header::ACCEPT_RANGES, "bytes".to_string()),
                                        ],
                                        Body::from(slice),
                                    )
                                        .into_response();
                                }
                            }
                        }
                        (StatusCode::OK, Body::from(data.as_ref().clone())).into_response()
                    }
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let url = format!("http://{}/test.bin", addr);
        let client = build_bound_http_client(None, DEFAULT_STALL_TIMEOUT).unwrap();
        let probe = probe_url(&url, &client).await.unwrap();
        assert!(probe.supports_ranges);
        assert_eq!(probe.total_bytes, shared.len() as u64);

        let dir = std::env::temp_dir().join(format!("mx_dl_test_{}", uuid::Uuid::new_v4()));
        let save_path = dir.join("test.bin");
        let loopback_adapter = NetworkAdapterInfo {
            id: "Loopback:127.0.0.1".into(),
            name: "Loopback".into(),
            description: "Loopback".into(),
            kind: crate::network::AdapterKind::Other,
            ip: "127.0.0.1".into(),
            gateway: None,
            luid: 0,
            is_ipv4: true,
            is_loopback: true,
            connected: true,
            enabled: true,
            link_speed_bps: 0,
            rx_bps: 0,
            tx_bps: 0,
            total_rx_bytes: 0,
            total_tx_bytes: 0,
        };

        let (sha, used) = run_download(
            "dl-test".into(),
            probe,
            save_path.clone(),
            vec![loopback_adapter],
            2,
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(sha, expected_hash);
        assert!(!used.is_empty());
        assert_eq!(fs::read(&save_path).unwrap().len(), shared.len());

        srv.abort();
        let _ = fs::remove_dir_all(&dir);
    }
}
