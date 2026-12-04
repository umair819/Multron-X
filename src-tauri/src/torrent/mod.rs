use anyhow::{anyhow, Context, Result};
use librqbit::api::TorrentIdOrHash;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ListenerMode, ListenerOptions, Session,
    SessionOptions, SessionPersistenceConfig,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::OnceCell;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentSummary {
    pub id: usize,
    pub info_hash: String,
    pub name: String,
    pub state: String,
    pub progress_bytes: u64,
    pub total_bytes: u64,
    pub download_bps: u64,
    pub upload_bps: u64,
    pub peers_connected: usize,
    pub finished: bool,
    pub error: Option<String>,
    pub bound_interface: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFileEntry {
    pub index: usize,
    pub name: String,
    pub length: u64,
    pub included: bool,
}

pub struct TorrentManager {
    download_dir: Mutex<PathBuf>,
    state_dir: PathBuf,
    bind_interface: Mutex<Option<String>>,
    session: OnceCell<Arc<Session>>,
}

impl TorrentManager {
    pub fn new(download_dir: PathBuf, state_dir: PathBuf) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&download_dir);
        let _ = std::fs::create_dir_all(&state_dir);
        Arc::new(Self {
            download_dir: Mutex::new(download_dir),
            state_dir,
            bind_interface: Mutex::new(None),
            session: OnceCell::new(),
        })
    }

    pub fn set_bind_interface(&self, iface: Option<String>) {
        *self.bind_interface.lock() = iface.filter(|s| !s.trim().is_empty());
    }

    async fn get_session(&self) -> Result<Arc<Session>> {
        let dl_dir = self.download_dir.lock().clone();
        let state_dir = self.state_dir.clone();
        let bind_iface = self.bind_interface.lock().clone();
        let sess = self
            .session
            .get_or_try_init(|| async move {
                let opts = SessionOptions {
                    fastresume: true,
                    persistence: Some(SessionPersistenceConfig::Json {
                        folder: Some(state_dir),
                    }),
                    listen: Some(ListenerOptions {
                        mode: ListenerMode::TcpAndUtp,
                        listen_addr: SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
                        enable_upnp_port_forwarding: true,
                        ..Default::default()
                    }),
                    bind_device_name: bind_iface,
                    ..Default::default()
                };
                Session::new_with_opts(dl_dir, opts)
                    .await
                    .context("Failed to initialize BitTorrent session")
            })
            .await?;
        Ok(sess.clone())
    }

    pub async fn add_magnet_or_url(
        &self,
        source: String,
        sequential: bool,
        only_files: Option<Vec<usize>>,
    ) -> Result<TorrentSummary> {
        let sess = self.get_session().await?;
        let clean = source.trim().to_string();
        let add = if clean.starts_with("magnet:") || clean.starts_with("http://") || clean.starts_with("https://") {
            AddTorrent::from_url(clean)
        } else {
            let bytes = std::fs::read(&clean).with_context(|| format!("Failed to read torrent file {}", clean))?;
            AddTorrent::from_bytes(bytes)
        };

        let opts = AddTorrentOptions {
            only_files,
            overwrite: true,
            ..Default::default()
        };
        let _ = sequential; // librqbit schedules sequential/streaming via piece selection when supported
        let resp = sess.add_torrent(add, Some(opts)).await?;
        let (id, handle) = match resp {
            AddTorrentResponse::Added(id, h) | AddTorrentResponse::AlreadyManaged(id, h) => (id, h),
            AddTorrentResponse::ListOnly(_) => return Err(anyhow!("Torrent opened in list-only mode")),
        };

        let stats = handle.stats();
        let bound = self.bind_interface.lock().clone();
        Ok(TorrentSummary {
            id,
            info_hash: handle.info_hash().as_string(),
            name: handle.name().unwrap_or_else(|| "Fetching metadata...".into()),
            state: format!("{:?}", stats.state),
            progress_bytes: stats.progress_bytes,
            total_bytes: stats.total_bytes,
            download_bps: stats.live.as_ref().map(|l| (l.download_speed.mbps * 1_000_000.0) as u64).unwrap_or(0),
            upload_bps: stats.live.as_ref().map(|l| (l.upload_speed.mbps * 1_000_000.0) as u64).unwrap_or(0),
            peers_connected: stats.live.as_ref().map(|l| l.snapshot.peer_stats.live as usize).unwrap_or(0),
            finished: stats.finished,
            error: stats.error,
            bound_interface: bound,
        })
    }

    pub async fn list(&self) -> Result<Vec<TorrentSummary>> {
        let Some(sess) = self.session.get() else {
            return Ok(Vec::new());
        };
        let bound = self.bind_interface.lock().clone();
        let out = sess.with_torrents(|torrents| {
            let mut items = Vec::new();
            for (id, handle) in torrents {
                let stats = handle.stats();
                items.push(TorrentSummary {
                    id,
                    info_hash: handle.info_hash().as_string(),
                    name: handle.name().unwrap_or_else(|| "Unknown Torrent".into()),
                    state: format!("{:?}", stats.state),
                    progress_bytes: stats.progress_bytes,
                    total_bytes: stats.total_bytes,
                    download_bps: stats.live.as_ref().map(|l| (l.download_speed.mbps * 1_000_000.0) as u64).unwrap_or(0),
                    upload_bps: stats.live.as_ref().map(|l| (l.upload_speed.mbps * 1_000_000.0) as u64).unwrap_or(0),
                    peers_connected: stats.live.as_ref().map(|l| l.snapshot.peer_stats.live as usize).unwrap_or(0),
                    finished: stats.finished,
                    error: stats.error,
                    bound_interface: bound.clone(),
                });
            }
            items
        });
        Ok(out)
    }

    pub async fn pause(&self, id: usize) -> Result<()> {
        let sess = self.get_session().await?;
        let handle = sess.get(TorrentIdOrHash::Id(id)).ok_or_else(|| anyhow!("Torrent not found"))?;
        sess.pause(&handle).await?;
        Ok(())
    }

    pub async fn resume(&self, id: usize) -> Result<()> {
        let sess = self.get_session().await?;
        let handle = sess.get(TorrentIdOrHash::Id(id)).ok_or_else(|| anyhow!("Torrent not found"))?;
        sess.unpause(&handle).await?;
        Ok(())
    }

    pub async fn remove(&self, id: usize, delete_files: bool) -> Result<()> {
        let sess = self.get_session().await?;
        sess.delete(TorrentIdOrHash::Id(id), delete_files).await?;
        Ok(())
    }
}
