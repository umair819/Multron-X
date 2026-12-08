use crate::database::{Database, DownloadRecord};
use crate::downloader::sanitize_filename;
use anyhow::{anyhow, bail, Context, Result};
use chrono::Utc;
use futures_util::StreamExt;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaToolsStatus {
    pub ytdlp_installed: bool,
    pub ytdlp_path: Option<String>,
    pub ffmpeg_installed: bool,
    pub ffmpeg_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaFormat {
    pub format_id: String,
    pub ext: String,
    pub resolution: String,
    pub fps: Option<f64>,
    pub filesize: Option<u64>,
    pub vcodec: String,
    pub acodec: String,
    pub has_video: bool,
    pub has_audio: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    pub url: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration_seconds: Option<f64>,
    pub thumbnail: Option<String>,
    pub is_playlist: bool,
    pub playlist_count: usize,
    pub formats: Vec<MediaFormat>,
    pub subtitles: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaDownloadTask {
    pub id: String,
    pub url: String,
    pub title: String,
    pub format_spec: String,
    pub audio_only: bool,
    pub include_subtitles: bool,
    pub status: String, // "downloading", "completed", "failed", "cancelled"
    pub percent: f64,
    pub speed_text: String,
    pub eta_text: String,
    pub save_dir: String,
    pub error: Option<String>,
}

pub struct MediaManager {
    tools_dir: PathBuf,
    db: Arc<Database>,
    tasks: Mutex<Vec<MediaDownloadTask>>,
    tokens: Mutex<HashMap<String, CancellationToken>>,
}

impl MediaManager {
    pub fn new(tools_dir: PathBuf, db: Arc<Database>) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&tools_dir);
        Arc::new(Self {
            tools_dir,
            db,
            tasks: Mutex::new(Vec::new()),
            tokens: Mutex::new(HashMap::new()),
        })
    }

    fn find_binary(&self, name: &str) -> Option<PathBuf> {
        let exe = if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_string()
        };
        let local = self.tools_dir.join(&exe);
        if local.is_file() {
            return Some(local);
        }
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let cand = dir.join(&exe);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
        None
    }

    pub fn status(&self) -> MediaToolsStatus {
        let ytdlp = self.find_binary("yt-dlp");
        let ffmpeg = self.find_binary("ffmpeg");
        MediaToolsStatus {
            ytdlp_installed: ytdlp.is_some(),
            ytdlp_path: ytdlp.map(|p| p.to_string_lossy().into_owned()),
            ffmpeg_installed: ffmpeg.is_some(),
            ffmpeg_path: ffmpeg.map(|p| p.to_string_lossy().into_owned()),
        }
    }

    pub async fn install_ytdlp(&self) -> Result<String> {
        let exe_name = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
        let url = if cfg!(windows) {
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
        } else {
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp"
        };
        let dest = self.tools_dir.join(exe_name);
        let tmp = self.tools_dir.join(format!("{exe_name}.tmp"));

        let client = reqwest::Client::builder()
            .user_agent("MultronX/0.1")
            .build()?;
        let resp = client.get(url).send().await?.error_for_status()?;
        let mut stream = resp.bytes_stream();
        let mut out = tokio::fs::File::create(&tmp).await?;
        use tokio::io::AsyncWriteExt;
        while let Some(chunk) = stream.next().await {
            let b = chunk?;
            out.write_all(&b).await?;
        }
        out.flush().await?;
        drop(out);
        if dest.exists() {
            let _ = std::fs::remove_file(&dest);
        }
        std::fs::rename(&tmp, &dest)?;
        Ok(dest.to_string_lossy().into_owned())
    }

    fn cmd_for(bin: &Path) -> Command {
        let mut c = Command::new(bin);
        #[cfg(windows)]
        c.creation_flags(CREATE_NO_WINDOW);
        c
    }

    fn find_js_runtime_arg(&self) -> Option<String> {
        if let Some(deno) = self.find_binary("deno") {
            return Some(format!("deno:{}", deno.display()));
        }
        if let Some(node) = self.find_binary("node") {
            return Some(format!("node:{}", node.display()));
        }
        None
    }

    pub async fn extract_info(&self, url: &str) -> Result<MediaInfo> {
        let ytdlp = self
            .find_binary("yt-dlp")
            .ok_or_else(|| anyhow!("yt-dlp is not installed. Click 'Install yt-dlp' in Video Downloader or Settings."))?;

        let mut cmd = Self::cmd_for(&ytdlp);
        if let Some(js_rt) = self.find_js_runtime_arg() {
            cmd.args(["--js-runtimes", &js_rt]);
        }
        let output = cmd
            .args(["--dump-single-json", "--no-warnings", "--flat-playlist", url])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .context("Failed to execute yt-dlp")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("yt-dlp error: {}", err.trim());
        }

        let val: Value = serde_json::from_slice(&output.stdout).context("Invalid JSON from yt-dlp")?;
        let is_playlist = val.get("entries").and_then(|e| e.as_array()).is_some();
        let playlist_count = val
            .get("entries")
            .and_then(|e| e.as_array())
            .map(|a| a.len())
            .unwrap_or(0);

        let title = val
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled Media")
            .to_string();
        let uploader = val.get("uploader").and_then(|v| v.as_str()).map(String::from);
        let duration_seconds = val.get("duration").and_then(|v| v.as_f64());
        let thumbnail = val.get("thumbnail").and_then(|v| v.as_str()).map(String::from);

        let mut formats = Vec::new();
        if let Some(arr) = val.get("formats").and_then(|v| v.as_array()) {
            for f in arr {
                let format_id = f.get("format_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let ext = f.get("ext").and_then(|v| v.as_str()).unwrap_or("mp4").to_string();
                let vcodec = f.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none").to_string();
                let acodec = f.get("acodec").and_then(|v| v.as_str()).unwrap_or("none").to_string();
                let has_video = vcodec != "none";
                let has_audio = acodec != "none";
                if !has_video && !has_audio {
                    continue;
                }
                let height = f.get("height").and_then(|v| v.as_u64());
                let resolution = if let Some(h) = height {
                    format!("{h}p")
                } else if !has_video {
                    "Audio".to_string()
                } else {
                    f.get("resolution").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string()
                };
                let fps = f.get("fps").and_then(|v| v.as_f64());
                let filesize = f
                    .get("filesize")
                    .or_else(|| f.get("filesize_approx"))
                    .and_then(|v| v.as_u64());
                let note = f.get("format_note").and_then(|v| v.as_str()).unwrap_or("").to_string();
                formats.push(MediaFormat {
                    format_id,
                    ext,
                    resolution,
                    fps,
                    filesize,
                    vcodec,
                    acodec,
                    has_video,
                    has_audio,
                    note,
                });
            }
        }

        let mut subtitles = Vec::new();
        if let Some(obj) = val.get("subtitles").and_then(|v| v.as_object()) {
            for k in obj.keys().take(20) {
                subtitles.push(k.clone());
            }
        }

        Ok(MediaInfo {
            url: url.to_string(),
            title,
            uploader,
            duration_seconds,
            thumbnail,
            is_playlist,
            playlist_count,
            formats,
            subtitles,
        })
    }

    pub fn list_tasks(&self) -> Vec<MediaDownloadTask> {
        self.tasks.lock().clone()
    }

    pub fn cancel_task(&self, id: &str) {
        if let Some(tok) = self.tokens.lock().remove(id) {
            tok.cancel();
        }
        let mut tasks = self.tasks.lock();
        if let Some(t) = tasks.iter_mut().find(|x| x.id == id) {
            t.status = "cancelled".into();
        }
    }

    pub fn start_download(
        self: &Arc<Self>,
        url: String,
        title: String,
        format_spec: String,
        audio_only: bool,
        include_subtitles: bool,
        save_dir: PathBuf,
        source_ip: Option<String>,
    ) -> Result<MediaDownloadTask> {
        let ytdlp = self
            .find_binary("yt-dlp")
            .ok_or_else(|| anyhow!("yt-dlp is not installed"))?;
        let ffmpeg = self.find_binary("ffmpeg");
        let js_runtime = self.find_js_runtime_arg();
        std::fs::create_dir_all(&save_dir)?;

        let id = uuid::Uuid::new_v4().to_string();
        let clean_title = sanitize_filename(&title);
        let initial_path = save_dir.join(&clean_title);
        let now = Utc::now().timestamp();
        let _ = self.db.upsert_download(&DownloadRecord {
            id: id.clone(),
            url: url.clone(),
            filename: clean_title,
            save_path: initial_path.to_string_lossy().into_owned(),
            category: "media".into(),
            status: "downloading".into(),
            priority: 2,
            total_bytes: 0,
            downloaded_bytes: 0,
            speed_bps: 0,
            supports_ranges: false,
            adapters_used: "[\"yt-dlp\"]".into(),
            sha256: None,
            error: None,
            headers_json: None,
            created_at: now,
            updated_at: now,
        });

        let task = MediaDownloadTask {
            id: id.clone(),
            url: url.clone(),
            title,
            format_spec: format_spec.clone(),
            audio_only,
            include_subtitles,
            status: "downloading".into(),
            percent: 0.0,
            speed_text: String::new(),
            eta_text: String::new(),
            save_dir: save_dir.to_string_lossy().into_owned(),
            error: None,
        };
        self.tasks.lock().insert(0, task.clone());

        let cancel = CancellationToken::new();
        self.tokens.lock().insert(id.clone(), cancel.clone());

        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut cmd = Self::cmd_for(&ytdlp);
            cmd.arg("--newline").arg("--no-warnings");
            if let Some(js_rt) = js_runtime.as_deref() {
                cmd.args(["--js-runtimes", js_rt]);
            }
            let has_ffmpeg = ffmpeg.is_some();
            if let Some(ff) = ffmpeg {
                if let Some(parent) = ff.parent() {
                    cmd.arg("--ffmpeg-location").arg(parent);
                }
            }
            if let Some(ip) = source_ip.filter(|s| !s.trim().is_empty()) {
                if ip.contains('.') {
                    cmd.arg("-4");
                }
                cmd.arg("--source-address").arg(ip);
            }
            if audio_only {
                if has_ffmpeg {
                    cmd.args(["-x", "--audio-format", "mp3", "--audio-quality", "0"]);
                } else {
                    cmd.args(["-f", "ba/b"]);
                }
            } else if !format_spec.trim().is_empty() {
                if !has_ffmpeg && format_spec == "bv*+ba/b" {
                    cmd.args(["-f", "b[ext=mp4]/b"]);
                } else {
                    cmd.arg("-f").arg(&format_spec);
                }
            } else if has_ffmpeg {
                cmd.args(["-f", "bv*+ba/b"]);
            } else {
                cmd.args(["-f", "b[ext=mp4]/b"]);
            }
            if include_subtitles {
                cmd.args(["--write-subs", "--sub-langs", "en.*,ur"]);
            }
            cmd.args(["--print", "after_move:__MX_FILE__:%(filepath)s"]);
            cmd.arg("-P").arg(&save_dir).arg(&url);
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

            let Ok(mut child) = cmd.spawn() else {
                let mut tasks = this.tasks.lock();
                if let Some(t) = tasks.iter_mut().find(|x| x.id == id) {
                    t.status = "failed".into();
                    t.error = Some("Failed to spawn yt-dlp".into());
                }
                return;
            };

            let stdout = child.stdout.take();
            let stderr = child.stderr.take();
            let err_handle = tokio::spawn(async move {
                let mut collected = Vec::new();
                if let Some(err) = stderr {
                    let mut lines = BufReader::new(err).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        if !line.trim().is_empty() {
                            collected.push(line);
                            if collected.len() > 8 {
                                collected.remove(0);
                            }
                        }
                    }
                }
                collected.join(" | ")
            });

            let mut resolved_filepath: Option<String> = None;
            if let Some(out) = stdout {
                let mut lines = BufReader::new(out).lines();
                loop {
                    let next = tokio::select! {
                        _ = cancel.cancelled() => {
                            let _ = child.kill().await;
                            break;
                        }
                        l = lines.next_line() => l,
                    };
                    let Ok(Some(line)) = next else { break; };
                    if let Some(fp) = line.strip_prefix("__MX_FILE__:") {
                        let clean_fp = fp.trim().to_string();
                        if !clean_fp.is_empty() {
                            resolved_filepath = Some(clean_fp);
                        }
                    } else if let Some(dest) = line.strip_prefix("[download] Destination:") {
                        let clean_dest = dest.trim().to_string();
                        if !clean_dest.is_empty() {
                            resolved_filepath = Some(clean_dest);
                        }
                    } else if let Some(rest) = line.strip_prefix("[Merger] Merging formats into \"") {
                        let clean_m = rest.trim_end_matches('"').trim().to_string();
                        if !clean_m.is_empty() {
                            resolved_filepath = Some(clean_m);
                        }
                    } else if line.contains("[download]") && line.contains('%') {
                        if let Some(pct) = parse_pct(&line) {
                            let mut tasks = this.tasks.lock();
                            if let Some(t) = tasks.iter_mut().find(|x| x.id == id) {
                                t.percent = pct;
                                if let Some(sp) = line.split(" at ").nth(1).and_then(|s| s.split(" ETA ").next()) {
                                    t.speed_text = sp.trim().to_string();
                                }
                                if let Some(eta) = line.split(" ETA ").nth(1) {
                                    t.eta_text = eta.trim().to_string();
                                }
                            }
                            if let Ok(Some(mut rec)) = this.db.get_download(&id) {
                                rec.downloaded_bytes = pct.round() as u64;
                                rec.total_bytes = 100;
                                rec.updated_at = Utc::now().timestamp();
                                let _ = this.db.upsert_download(&rec);
                            }
                        }
                    }
                }
            }

            let status = child.wait().await;
            let stderr_msg = err_handle.await.unwrap_or_default();
            this.tokens.lock().remove(&id);
            let mut final_status = "failed".to_string();
            let mut final_err: Option<String> = None;
            {
                let mut tasks = this.tasks.lock();
                if let Some(t) = tasks.iter_mut().find(|x| x.id == id) {
                    if cancel.is_cancelled() {
                        t.status = "cancelled".into();
                        final_status = "cancelled".into();
                    } else if matches!(status, Ok(s) if s.success()) {
                        t.status = "completed".into();
                        t.percent = 100.0;
                        t.error = None;
                        final_status = "completed".into();
                    } else {
                        t.status = "failed".into();
                        let msg = if stderr_msg.is_empty() {
                            "yt-dlp exited with an error".into()
                        } else {
                            stderr_msg
                        };
                        t.error = Some(msg.clone());
                        final_err = Some(msg);
                    }
                }
            }

            if let Ok(Some(mut rec)) = this.db.get_download(&id) {
                rec.status = final_status.clone();
                rec.speed_bps = 0;
                rec.error = final_err;
                if let Some(fp) = resolved_filepath {
                    let p = PathBuf::from(&fp);
                    if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
                        rec.filename = fname.to_string();
                    }
                    rec.save_path = fp.clone();
                    if let Ok(meta) = std::fs::metadata(&p) {
                        rec.total_bytes = meta.len();
                        rec.downloaded_bytes = meta.len();
                    }
                } else if final_status == "completed" {
                    rec.downloaded_bytes = rec.total_bytes;
                }
                rec.updated_at = Utc::now().timestamp();
                let _ = this.db.upsert_download(&rec);
            }
        });

        Ok(task)
    }
}

fn parse_pct(line: &str) -> Option<f64> {
    let idx = line.find('%')?;
    let before = line[..idx].split_whitespace().last()?;
    before.parse::<f64>().ok()
}
