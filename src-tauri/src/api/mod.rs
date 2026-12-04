use crate::downloader::DownloadProgressEvent;
use crate::media::MediaManager;
use crate::scheduler::DownloadScheduler;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

pub const DEFAULT_BRIDGE_PORT: u16 = 47890;

#[derive(Clone)]
pub struct ApiState {
    pub token: String,
    pub scheduler: Arc<DownloadScheduler>,
    pub media: Arc<MediaManager>,
    pub on_progress: Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddUrlPayload {
    pub url: String,
    pub filename: Option<String>,
    pub priority: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchUrlsPayload {
    pub urls: Vec<String>,
    pub priority: Option<i32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthRes {
    ok: bool,
    app: &'static str,
    version: &'static str,
}

fn is_allowed_origin(origin: &str) -> bool {
    origin.starts_with("chrome-extension://")
        || origin.starts_with("moz-extension://")
        || origin.starts_with("extension://")
        || origin.starts_with("http://127.0.0.1")
        || origin.starts_with("http://localhost")
}

fn cors_headers(origin: Option<&str>) -> HeaderMap {
    let mut map = HeaderMap::new();
    if let Some(o) = origin.filter(|o| is_allowed_origin(o)) {
        if let Ok(val) = HeaderValue::from_str(o) {
            map.insert("Access-Control-Allow-Origin", val);
        }
    }
    map.insert(
        "Access-Control-Allow-Methods",
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    map.insert(
        "Access-Control-Allow-Headers",
        HeaderValue::from_static("Content-Type, Authorization"),
    );
    map
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    if let Some(val) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        if let Some(tok) = val.strip_prefix("Bearer ") {
            return tok.trim() == expected;
        }
    }
    false
}

async fn health() -> impl IntoResponse {
    (
        StatusCode::OK,
        cors_headers(None),
        Json(HealthRes {
            ok: true,
            app: "Multron X",
            version: env!("CARGO_PKG_VERSION"),
        }),
    )
}

async fn options_handler(headers: HeaderMap) -> Response {
    let origin = headers.get("origin").and_then(|v| v.to_str().ok());
    (StatusCode::NO_CONTENT, cors_headers(origin)).into_response()
}

async fn add_download(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(body): Json<AddUrlPayload>,
) -> Response {
    let origin = headers.get("origin").and_then(|v| v.to_str().ok());
    let ch = cors_headers(origin);
    if !authorized(&headers, &state.token) {
        return (StatusCode::UNAUTHORIZED, ch, Json(json!({ "error": "Invalid or missing bridge token" }))).into_response();
    }
    if body.url.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, ch, Json(json!({ "error": "URL is required" }))).into_response();
    }
    match state
        .scheduler
        .enqueue_direct(
            body.url,
            body.filename,
            None,
            body.priority.unwrap_or(2),
            state.on_progress.clone(),
        )
        .await
    {
        Ok(rec) => (StatusCode::OK, ch, Json(json!({ "ok": true, "download": rec }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, ch, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn add_batch(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(body): Json<BatchUrlsPayload>,
) -> Response {
    let origin = headers.get("origin").and_then(|v| v.to_str().ok());
    let ch = cors_headers(origin);
    if !authorized(&headers, &state.token) {
        return (StatusCode::UNAUTHORIZED, ch, Json(json!({ "error": "Invalid or missing bridge token" }))).into_response();
    }
    let mut queued = 0usize;
    let mut errors = Vec::new();
    for url in body.urls.into_iter().take(50) {
        match state
            .scheduler
            .enqueue_direct(url, None, None, body.priority.unwrap_or(2), state.on_progress.clone())
            .await
        {
            Ok(_) => queued += 1,
            Err(e) => errors.push(e.to_string()),
        }
    }
    (StatusCode::OK, ch, Json(json!({ "ok": true, "queued": queued, "errors": errors }))).into_response()
}

pub fn start_local_api(state: ApiState, port: u16) {
    tauri::async_runtime::spawn(async move {
        let app = Router::new()
            .route("/health", get(health))
            .route("/api/v1/downloads", post(add_download).options(options_handler))
            .route("/api/v1/downloads/batch", post(add_batch).options(options_handler))
            .with_state(state);

        if let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            let _ = axum::serve(listener, app).await;
        }
    });
}
