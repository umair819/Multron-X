use anyhow::Result;
use parking_lot::Mutex;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRecord {
    pub id: String,
    pub url: String,
    pub filename: String,
    pub save_path: String,
    pub category: String, // "direct", "media", "torrent"
    pub status: String,   // "queued", "downloading", "paused", "completed", "failed", "cancelled"
    pub priority: i32,    // 1=Low, 2=Normal, 3=High
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub supports_ranges: bool,
    pub adapters_used: String, // JSON array of adapter IDs/names
    pub sha256: Option<String>,
    pub error: Option<String>,
    pub headers_json: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAccount {
    pub id: String,
    pub provider: String,   // "google_drive", "dropbox", "onedrive", "mediafire", "custom"
    pub label: String,
    pub auth_type: String,  // "oauth_token", "cookie", "basic", "bearer"
    pub username: Option<String>,
    pub secret: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAccountPublic {
    pub id: String,
    pub provider: String,
    pub label: String,
    pub auth_type: String,
    pub username: Option<String>,
    pub secret_preview: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkRecord {
    pub download_id: String,
    pub chunk_index: u32,
    pub start_byte: u64,
    pub end_byte: u64,
    pub downloaded_byte: u64,
    pub status: String,
    pub adapter_id: Option<String>,
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Arc<Self>> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS downloads (
                id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                filename TEXT NOT NULL,
                save_path TEXT NOT NULL,
                category TEXT NOT NULL DEFAULT 'direct',
                status TEXT NOT NULL DEFAULT 'queued',
                priority INTEGER NOT NULL DEFAULT 2,
                total_bytes INTEGER NOT NULL DEFAULT 0,
                downloaded_bytes INTEGER NOT NULL DEFAULT 0,
                speed_bps INTEGER NOT NULL DEFAULT 0,
                supports_ranges INTEGER NOT NULL DEFAULT 0,
                adapters_used TEXT NOT NULL DEFAULT '[]',
                sha256 TEXT,
                error TEXT,
                headers_json TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS cloud_accounts (
                id TEXT PRIMARY KEY,
                provider TEXT NOT NULL,
                label TEXT NOT NULL,
                auth_type TEXT NOT NULL,
                username TEXT,
                secret TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS download_chunks (
                download_id TEXT NOT NULL,
                chunk_index INTEGER NOT NULL,
                start_byte INTEGER NOT NULL,
                end_byte INTEGER NOT NULL,
                downloaded_byte INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'pending',
                adapter_id TEXT,
                PRIMARY KEY (download_id, chunk_index),
                FOREIGN KEY (download_id) REFERENCES downloads(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;

        // Safe migration for existing databases
        let _ = conn.execute("ALTER TABLE downloads ADD COLUMN headers_json TEXT", []);

        // Crash recovery: any active downloads interrupted by an unclean exit become paused.
        conn.execute(
            "UPDATE downloads SET status = 'paused', speed_bps = 0 WHERE status = 'downloading'",
            [],
        )?;

        Ok(Arc::new(Self {
            conn: Mutex::new(conn),
        }))
    }

    pub fn upsert_download(&self, rec: &DownloadRecord) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "
            INSERT INTO downloads (
                id, url, filename, save_path, category, status, priority,
                total_bytes, downloaded_bytes, speed_bps, supports_ranges,
                adapters_used, sha256, error, headers_json, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
            ON CONFLICT(id) DO UPDATE SET
                filename = excluded.filename,
                save_path = excluded.save_path,
                status = excluded.status,
                priority = excluded.priority,
                total_bytes = excluded.total_bytes,
                downloaded_bytes = excluded.downloaded_bytes,
                speed_bps = excluded.speed_bps,
                supports_ranges = excluded.supports_ranges,
                adapters_used = excluded.adapters_used,
                sha256 = excluded.sha256,
                error = excluded.error,
                headers_json = excluded.headers_json,
                updated_at = excluded.updated_at
            ",
            params![
                rec.id,
                rec.url,
                rec.filename,
                rec.save_path,
                rec.category,
                rec.status,
                rec.priority,
                rec.total_bytes as i64,
                rec.downloaded_bytes as i64,
                rec.speed_bps as i64,
                if rec.supports_ranges { 1 } else { 0 },
                rec.adapters_used,
                rec.sha256,
                rec.error,
                rec.headers_json,
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadRecord>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, url, filename, save_path, category, status, priority,
                    total_bytes, downloaded_bytes, speed_bps, supports_ranges,
                    adapters_used, sha256, error, headers_json, created_at, updated_at
             FROM downloads ORDER BY priority DESC, created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(DownloadRecord {
                id: row.get(0)?,
                url: row.get(1)?,
                filename: row.get(2)?,
                save_path: row.get(3)?,
                category: row.get(4)?,
                status: row.get(5)?,
                priority: row.get(6)?,
                total_bytes: row.get::<_, i64>(7)?.max(0) as u64,
                downloaded_bytes: row.get::<_, i64>(8)?.max(0) as u64,
                speed_bps: row.get::<_, i64>(9)?.max(0) as u64,
                supports_ranges: row.get::<_, i64>(10)? != 0,
                adapters_used: row.get(11)?,
                sha256: row.get(12)?,
                error: row.get(13)?,
                headers_json: row.get(14)?,
                created_at: row.get(15)?,
                updated_at: row.get(16)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_download(&self, id: &str) -> Result<Option<DownloadRecord>> {
        let all = self.list_downloads()?;
        Ok(all.into_iter().find(|d| d.id == id))
    }

    pub fn has_active_url(&self, url: &str) -> Result<bool> {
        let conn = self.conn.lock();
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM downloads WHERE url = ?1 AND status IN ('queued', 'downloading', 'paused')",
            params![url],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn delete_download(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM downloads WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT value FROM settings WHERE key = ?1")?;
        let mut rows = stmt.query(params![key])?;
        if let Some(r) = rows.next()? {
            Ok(Some(r.get(0)?))
        } else {
            Ok(None)
        }
    }

    pub fn upsert_cloud_account(&self, acc: &CloudAccount) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "
            INSERT INTO cloud_accounts (id, provider, label, auth_type, username, secret, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                provider = excluded.provider,
                label = excluded.label,
                auth_type = excluded.auth_type,
                username = excluded.username,
                secret = excluded.secret
            ",
            params![
                acc.id,
                acc.provider,
                acc.label,
                acc.auth_type,
                acc.username,
                acc.secret,
                acc.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_cloud_accounts_raw(&self) -> Result<Vec<CloudAccount>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, provider, label, auth_type, username, secret, created_at FROM cloud_accounts ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(CloudAccount {
                id: row.get(0)?,
                provider: row.get(1)?,
                label: row.get(2)?,
                auth_type: row.get(3)?,
                username: row.get(4)?,
                secret: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_cloud_accounts_public(&self) -> Result<Vec<CloudAccountPublic>> {
        let all = self.list_cloud_accounts_raw()?;
        Ok(all
            .into_iter()
            .map(|a| {
                let len = a.secret.len();
                let preview = if len <= 8 {
                    "••••".to_string()
                } else {
                    format!("{}••••{}", &a.secret[..4], &a.secret[len - 4..])
                };
                CloudAccountPublic {
                    id: a.id,
                    provider: a.provider,
                    label: a.label,
                    auth_type: a.auth_type,
                    username: a.username,
                    secret_preview: preview,
                    created_at: a.created_at,
                }
            })
            .collect())
    }

    pub fn get_cloud_account(&self, id: &str) -> Result<Option<CloudAccount>> {
        let all = self.list_cloud_accounts_raw()?;
        Ok(all.into_iter().find(|a| a.id == id))
    }

    pub fn delete_cloud_account(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM cloud_accounts WHERE id = ?1", params![id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_db_crud_and_crash_recovery() {
        let dir = std::env::temp_dir().join(format!("mx_db_test_{}", uuid::Uuid::new_v4()));
        let db_path = dir.join("multron_x.db");
        let db = Database::open(&db_path).unwrap();
        let rec = DownloadRecord {
            id: "d1".into(),
            url: "https://example.com/file.zip".into(),
            filename: "file.zip".into(),
            save_path: dir.join("file.zip").to_string_lossy().into_owned(),
            category: "direct".into(),
            status: "downloading".into(),
            priority: 2,
            total_bytes: 1024,
            downloaded_bytes: 512,
            speed_bps: 1000,
            supports_ranges: true,
            adapters_used: "[]".into(),
            sha256: None,
            error: None,
            headers_json: None,
            created_at: 100,
            updated_at: 100,
        };
        db.upsert_download(&rec).unwrap();
        assert!(db.has_active_url("https://example.com/file.zip").unwrap());
        drop(db);

        // Re-open simulates restart after crash -> downloading must recover to paused
        let db2 = Database::open(&db_path).unwrap();
        let got = db2.get_download("d1").unwrap().unwrap();
        assert_eq!(got.status, "paused");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
