pub mod api;
pub mod browser;
pub mod cloud;
pub mod database;
pub mod downloader;
pub mod media;
pub mod network;
pub mod scheduler;
pub mod torrent;

use crate::api::{start_local_api, ApiState, DEFAULT_BRIDGE_PORT};
use crate::browser::{default_bridge_info, BrowserBridgeInfo};
use crate::cloud::{resolve_cloud_url, CloudResolveResult};
use crate::database::{CloudAccount, CloudAccountPublic, Database, DownloadRecord};
use crate::downloader::{DownloadProgressEvent, RequestHeaders};
use crate::media::{MediaDownloadTask, MediaInfo, MediaManager, MediaToolsStatus};
use crate::network::{NetworkAdapterInfo, NetworkManager};
use crate::scheduler::DownloadScheduler;
use crate::torrent::{TorrentManager, TorrentSummary};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    pub db: Arc<Database>,
    pub network: Arc<NetworkManager>,
    pub scheduler: Arc<DownloadScheduler>,
    pub media: Arc<MediaManager>,
    pub torrent: Arc<TorrentManager>,
    pub bridge_token: String,
    pub bridge_port: u16,
    pub on_progress: Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSummary {
    pub total_download_bps: u64,
    pub total_upload_bps: u64,
    pub active_downloads: usize,
    pub completed_downloads: usize,
    pub failed_downloads: usize,
    pub active_adapters: usize,
    pub adapters: Vec<NetworkAdapterInfo>,
}

#[tauri::command]
fn get_dashboard_summary(state: State<'_, AppState>) -> Result<DashboardSummary, String> {
    let adapters = state.network.refresh().unwrap_or_else(|_| state.network.list());
    let downloads = state.db.list_downloads().map_err(|e| e.to_string())?;
    let total_download_bps: u64 = adapters.iter().filter(|a| a.connected).map(|a| a.rx_bps).sum();
    let total_upload_bps: u64 = adapters.iter().filter(|a| a.connected).map(|a| a.tx_bps).sum();
    let active_downloads = downloads.iter().filter(|d| d.status == "downloading").count();
    let completed_downloads = downloads.iter().filter(|d| d.status == "completed").count();
    let failed_downloads = downloads.iter().filter(|d| d.status == "failed").count();
    let active_adapters = adapters.iter().filter(|a| a.enabled && a.connected).count();
    Ok(DashboardSummary {
        total_download_bps,
        total_upload_bps,
        active_downloads,
        completed_downloads,
        failed_downloads,
        active_adapters,
        adapters,
    })
}

#[tauri::command]
fn refresh_adapters(state: State<'_, AppState>) -> Result<Vec<NetworkAdapterInfo>, String> {
    state.network.refresh().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_adapter_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<Vec<NetworkAdapterInfo>, String> {
    Ok(state.network.set_adapter_enabled(&id, enabled))
}

#[tauri::command]
fn set_auto_select_adapters(state: State<'_, AppState>, auto: bool) -> bool {
    state.network.set_auto_select(auto);
    state.network.is_auto_select()
}

#[tauri::command]
fn list_downloads(state: State<'_, AppState>) -> Result<Vec<DownloadRecord>, String> {
    state.db.list_downloads().map_err(|e| e.to_string())
}

#[tauri::command]
async fn enqueue_download(
    state: State<'_, AppState>,
    url: String,
    filename: Option<String>,
    priority: Option<i32>,
) -> Result<DownloadRecord, String> {
    state
        .scheduler
        .enqueue_direct(
            url,
            filename,
            None,
            priority.unwrap_or(2),
            state.on_progress.clone(),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn pause_download(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.scheduler.pause(&id).map_err(|e| e.to_string())
}

#[tauri::command]
async fn resume_download(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state
        .scheduler
        .resume(&id, state.on_progress.clone())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_download(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let _ = state.scheduler.pause(&id);
    state.db.delete_download(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_download_dir(state: State<'_, AppState>) -> String {
    state.scheduler.get_default_dir().to_string_lossy().into_owned()
}

#[tauri::command]
fn set_download_dir(state: State<'_, AppState>, path: String) -> Result<String, String> {
    let p = PathBuf::from(&path);
    state.scheduler.set_default_dir(p).map_err(|e| e.to_string())?;
    Ok(path)
}

#[tauri::command]
fn set_conns_per_adapter(state: State<'_, AppState>, count: usize) {
    state.scheduler.set_conns_per_adapter(count);
}

#[tauri::command]
fn media_tools_status(state: State<'_, AppState>) -> MediaToolsStatus {
    state.media.status()
}

#[tauri::command]
async fn install_ytdlp(state: State<'_, AppState>) -> Result<String, String> {
    state.media.install_ytdlp().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn extract_media_info(state: State<'_, AppState>, url: String) -> Result<MediaInfo, String> {
    state.media.extract_info(&url).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_media_download(
    state: State<'_, AppState>,
    url: String,
    title: String,
    format_spec: String,
    audio_only: bool,
    include_subtitles: bool,
) -> Result<MediaDownloadTask, String> {
    let dir = state.scheduler.get_default_dir().join("Media");
    state
        .media
        .start_download(
            url,
            title,
            format_spec,
            audio_only,
            include_subtitles,
            dir,
            None,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_media_tasks(state: State<'_, AppState>) -> Vec<MediaDownloadTask> {
    state.media.list_tasks()
}

#[tauri::command]
fn cancel_media_task(state: State<'_, AppState>, id: String) {
    state.media.cancel_task(&id);
}

#[tauri::command]
async fn add_torrent(
    state: State<'_, AppState>,
    source: String,
    sequential: Option<bool>,
) -> Result<TorrentSummary, String> {
    state
        .torrent
        .add_magnet_or_url(source, sequential.unwrap_or(false), None)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_torrents(state: State<'_, AppState>) -> Result<Vec<TorrentSummary>, String> {
    state.torrent.list().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn pause_torrent(state: State<'_, AppState>, id: usize) -> Result<(), String> {
    state.torrent.pause(id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn resume_torrent(state: State<'_, AppState>, id: usize) -> Result<(), String> {
    state.torrent.resume(id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_torrent(
    state: State<'_, AppState>,
    id: usize,
    delete_files: bool,
) -> Result<(), String> {
    state
        .torrent
        .remove(id, delete_files)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_torrent_adapter(state: State<'_, AppState>, iface: Option<String>) {
    state.torrent.set_bind_interface(iface);
}

#[tauri::command]
fn open_path_in_explorer(path: String, select_file: bool) -> Result<(), String> {
    let p = PathBuf::from(&path);
    #[cfg(windows)]
    {
        if select_file && p.is_file() {
            std::process::Command::new("explorer")
                .args(["/select,", &path])
                .spawn()
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        let dir = if p.is_dir() {
            p
        } else {
            p.parent().map(|x| x.to_path_buf()).unwrap_or(p)
        };
        std::process::Command::new("explorer")
            .arg(dir)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        let _ = (p, select_file);
        Ok(())
    }
}

#[tauri::command]
fn open_downloaded_file(app: AppHandle, path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err("File does not exist on disk yet".into());
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(path, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_browser_bridge_info(state: State<'_, AppState>) -> BrowserBridgeInfo {
    default_bridge_info(state.bridge_port, state.bridge_token.clone(), true)
}

#[tauri::command]
async fn resolve_cloud_transfer(
    state: State<'_, AppState>,
    url: String,
    account_id: Option<String>,
) -> Result<CloudResolveResult, String> {
    let provider = crate::cloud::detect_provider(&url);
    let account = match account_id.filter(|s| !s.trim().is_empty()) {
        Some(id) => state.db.get_cloud_account(&id).map_err(|e| e.to_string())?,
        None => state
            .db
            .list_cloud_accounts_raw()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|a| a.provider == provider),
    };
    resolve_cloud_url(&url, account.as_ref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_cloud_download(
    state: State<'_, AppState>,
    direct_url: String,
    filename: Option<String>,
    headers: RequestHeaders,
    provider: Option<String>,
) -> Result<DownloadRecord, String> {
    let cat = provider.unwrap_or_else(|| "cloud".into());
    state
        .scheduler
        .enqueue_direct_with_headers(
            direct_url,
            filename,
            None,
            2,
            cat,
            headers,
            state.on_progress.clone(),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_cloud_accounts(state: State<'_, AppState>) -> Result<Vec<CloudAccountPublic>, String> {
    state.db.list_cloud_accounts_public().map_err(|e| e.to_string())
}

#[tauri::command]
fn save_cloud_account(
    state: State<'_, AppState>,
    provider: String,
    label: String,
    auth_type: String,
    username: Option<String>,
    secret: String,
) -> Result<Vec<CloudAccountPublic>, String> {
    if label.trim().is_empty() || secret.trim().is_empty() {
        return Err("Account label and token/cookie/password are required".into());
    }
    let acc = CloudAccount {
        id: uuid::Uuid::new_v4().to_string(),
        provider: provider.trim().to_string(),
        label: label.trim().to_string(),
        auth_type: auth_type.trim().to_string(),
        username: username.filter(|u| !u.trim().is_empty()),
        secret: secret.trim().to_string(),
        created_at: chrono::Utc::now().timestamp(),
    };
    state.db.upsert_cloud_account(&acc).map_err(|e| e.to_string())?;
    state.db.list_cloud_accounts_public().map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_cloud_account(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<CloudAccountPublic>, String> {
    state.db.delete_cloud_account(&id).map_err(|e| e.to_string())?;
    state.db.list_cloud_accounts_public().map_err(|e| e.to_string())
}

fn emit_progress_factory(app: AppHandle) -> Arc<dyn Fn(DownloadProgressEvent) + Send + Sync> {
    Arc::new(move |ev: DownloadProgressEvent| {
        let _ = app.emit("download-progress", ev);
    })
}

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,librqbit=warn".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_focus();
            }
        }))
        .setup(|app| {
            let app_data = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("MultronX"));
            let dl_dir = app
                .path()
                .download_dir()
                .unwrap_or_else(|_| app_data.join("Downloads"))
                .join("Multron X");

            let db = Database::open(&app_data.join("multron_x.db"))?;
            let saved_dir = db
                .get_setting("download_dir")
                .ok()
                .flatten()
                .map(PathBuf::from)
                .unwrap_or(dl_dir);

            let token = match db.get_setting("bridge_token").ok().flatten() {
                Some(t) if !t.is_empty() => t,
                _ => {
                    let t = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
                    let _ = db.set_setting("bridge_token", &t);
                    t
                }
            };

            let network = NetworkManager::new();
            let scheduler = DownloadScheduler::new(db.clone(), network.clone(), saved_dir.clone());
            let media = MediaManager::new(app_data.join("tools"), db.clone());
            let torrent = TorrentManager::new(saved_dir.join("Torrents"), app_data.join("torrent_state"));
            let on_progress = emit_progress_factory(app.handle().clone());

            tauri::async_runtime::spawn({
                let scheduler = scheduler.clone();
                let media = media.clone();
                let on_progress = on_progress.clone();
                let token = token.clone();
                async move {
                    start_local_api(
                        ApiState {
                            token,
                            scheduler,
                            media,
                            on_progress,
                        },
                        DEFAULT_BRIDGE_PORT,
                    );
                }
            });

            app.manage(AppState {
                db,
                network,
                scheduler,
                media,
                torrent,
                bridge_token: token,
                bridge_port: DEFAULT_BRIDGE_PORT,
                on_progress,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_dashboard_summary,
            refresh_adapters,
            set_adapter_enabled,
            set_auto_select_adapters,
            list_downloads,
            enqueue_download,
            pause_download,
            resume_download,
            delete_download,
            get_download_dir,
            set_download_dir,
            set_conns_per_adapter,
            media_tools_status,
            install_ytdlp,
            extract_media_info,
            start_media_download,
            list_media_tasks,
            cancel_media_task,
            add_torrent,
            list_torrents,
            pause_torrent,
            resume_torrent,
            remove_torrent,
            set_torrent_adapter,
            open_path_in_explorer,
            open_downloaded_file,
            get_browser_bridge_info,
            resolve_cloud_transfer,
            start_cloud_download,
            list_cloud_accounts,
            save_cloud_account,
            delete_cloud_account
        ])
        .run(tauri::generate_context!())
        .expect("error while running Multron X");
}
