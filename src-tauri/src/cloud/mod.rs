use crate::database::CloudAccount;
use crate::downloader::{filename_from_url, probe_url_with_headers, RequestHeaders};
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use reqwest::header;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedCloudFile {
    pub direct_url: String,
    pub filename: String,
    pub size_bytes: u64,
    pub supports_ranges: bool,
    pub headers: RequestHeaders,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudResolveResult {
    pub provider: String,
    pub original_url: String,
    pub requires_auth: bool,
    pub auth_hint: Option<String>,
    pub files: Vec<ResolvedCloudFile>,
}

fn cloud_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(BROWSER_UA)
        .cookie_store(true)
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(30))
        .build()?)
}

pub fn detect_provider(url: &str) -> &'static str {
    let lower = url.to_ascii_lowercase();
    if lower.contains("drive.google.com") || lower.contains("usercontent.google.com") || lower.contains("docs.google.com") {
        "google_drive"
    } else if lower.contains("wetransfer.com") || lower.contains("we.tl/") {
        "wetransfer"
    } else if lower.contains("sendgb.com") {
        "sendgb"
    } else if lower.contains("dropbox.com") || lower.contains("dropboxusercontent.com") {
        "dropbox"
    } else if lower.contains("mediafire.com") {
        "mediafire"
    } else if lower.contains("gofile.io") {
        "gofile"
    } else if lower.contains("pixeldrain.com") {
        "pixeldrain"
    } else if lower.contains("1drv.ms") || lower.contains("onedrive.live.com") || lower.contains("sharepoint.com") {
        "onedrive"
    } else {
        "custom"
    }
}

pub fn extract_gdrive_folder_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !host.contains("google.com") {
        return None;
    }
    let segs: Vec<&str> = parsed.path().split('/').filter(|s| !s.is_empty()).collect();
    for win in segs.windows(2) {
        if win[0] == "folders" && !win[1].is_empty() {
            return Some(win[1].to_string());
        }
    }
    None
}

pub fn extract_gdrive_file_id(url: &str) -> Option<(String, Option<&'static str>)> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !host.contains("google.com") {
        return None;
    }
    let path = parsed.path();
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();

    // Google Docs/Sheets/Slides export URLs
    if host == "docs.google.com" && segs.len() >= 3 && segs[1] == "d" {
        let id = segs[2].to_string();
        let kind = match segs[0] {
            "document" => Some("docx"),
            "spreadsheets" => Some("xlsx"),
            "presentation" => Some("pptx"),
            _ => None,
        };
        return Some((id, kind));
    }

    // /file/d/<ID>/view or /d/<ID>/...
    for win in segs.windows(2) {
        if win[0] == "d" && !win[1].is_empty() && win[1] != "folders" {
            return Some((win[1].to_string(), None));
        }
    }

    // ?id=<ID>
    for (k, v) in parsed.query_pairs() {
        if k == "id" && !v.is_empty() {
            return Some((v.into_owned(), None));
        }
    }

    None
}

fn build_headers_from_account(account: Option<&CloudAccount>) -> RequestHeaders {
    let Some(acc) = account else {
        return RequestHeaders {
            user_agent: Some(BROWSER_UA.to_string()),
            ..Default::default()
        };
    };
    let mut hdrs = RequestHeaders {
        user_agent: Some(BROWSER_UA.to_string()),
        ..Default::default()
    };
    match acc.auth_type.as_str() {
        "oauth_token" | "bearer" => {
            let tok = acc.secret.trim().trim_start_matches("Bearer ").trim();
            hdrs.authorization = Some(format!("Bearer {tok}"));
        }
        "cookie" => {
            hdrs.cookie = Some(acc.secret.trim().to_string());
        }
        "basic" => {
            let user = acc.username.as_deref().unwrap_or("");
            let encoded = base64::engine::general_purpose::STANDARD
                .encode(format!("{user}:{}", acc.secret));
            hdrs.authorization = Some(format!("Basic {encoded}"));
        }
        _ => {}
    }
    hdrs
}

fn parse_html_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let double = format!("{attr}=\"");
    if let Some(pos) = tag.find(&double) {
        let rest = &tag[pos + double.len()..];
        if let Some(end) = rest.find('"') {
            return Some(&rest[..end]);
        }
    }
    let single = format!("{attr}='");
    if let Some(pos) = tag.find(&single) {
        let rest = &tag[pos + single.len()..];
        if let Some(end) = rest.find('\'') {
            return Some(&rest[..end]);
        }
    }
    None
}

pub fn parse_gdrive_confirm_form(html: &str) -> Option<String> {
    let form_start = html.find("id=\"download-form\"")
        .or_else(|| html.find("action=\"https://drive.usercontent.google.com/download"))?;
    let slice = &html[form_start.saturating_sub(120)..];
    let form_end = slice.find("</form>").unwrap_or(slice.len().min(4096));
    let form_html = &slice[..form_end];

    let action = parse_html_attr(form_html, "action")
        .unwrap_or("https://drive.usercontent.google.com/download")
        .replace("&amp;", "&");

    let mut parsed = url::Url::parse(&action).ok()?;
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut cursor = form_html;
    while let Some(idx) = cursor.find("<input") {
        let rest = &cursor[idx..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..=end];
        if let (Some(name), Some(val)) = (parse_html_attr(tag, "name"), parse_html_attr(tag, "value")) {
            pairs.push((name.to_string(), val.replace("&amp;", "&")));
        }
        cursor = &rest[end + 1..];
    }

    if pairs.is_empty() {
        return None;
    }
    {
        let mut qp = parsed.query_pairs_mut();
        for (k, v) in pairs {
            qp.append_pair(&k, &v);
        }
    }
    Some(parsed.to_string())
}

fn extract_mediafire_direct_link(html: &str) -> Option<String> {
    let idx = html.find("id=\"downloadButton\"")
        .or_else(|| html.find("aria-label=\"Download file\""))?;
    let start = idx.saturating_sub(300);
    let end = (idx + 600).min(html.len());
    let snippet = &html[start..end];
    if let Some(href) = parse_html_attr(snippet, "href") {
        if href.starts_with("http://") || href.starts_with("https://") {
            return Some(href.to_string());
        }
    }
    None
}

async fn resolve_google_drive(url: &str, account: Option<&CloudAccount>) -> Result<CloudResolveResult> {
    let client = cloud_client()?;
    let lower = url.to_ascii_lowercase();

    // Case 0A: Direct usercontent.google.com/download/... (Takeout ZIP, Drive Folder ZIP, pre-signed direct download)
    if lower.contains("usercontent.google.com/download") && extract_gdrive_file_id(url).is_none() {
        let hdrs = build_headers_from_account(account);
        let mut req = client.get(url);
        if let Some(c) = hdrs.cookie.as_deref() {
            req = req.header(header::COOKIE, c);
        }
        if let Some(a) = hdrs.authorization.as_deref() {
            req = req.header(header::AUTHORIZATION, a);
        }
        let resp = req.send().await.context("Failed to contact Google Drive download host")?;
        let final_url = resp.url().to_string();
        if final_url.contains("accounts.google.com") || resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            return Ok(CloudResolveResult {
                provider: "google_drive".into(),
                original_url: url.into(),
                requires_auth: true,
                auth_hint: Some("This Google Takeout / Folder ZIP link requires your logged-in Google Session Cookie (or let the Multron X Browser Extension capture the download automatically).".into()),
                files: vec![],
            });
        }
        let ctype = resp.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
        if ctype.contains("text/html") {
            let html = resp.text().await.unwrap_or_default();
            if let Some(confirmed_url) = parse_gdrive_confirm_form(&html) {
                let probe = probe_url_with_headers(&confirmed_url, &client, &hdrs).await.ok();
                return Ok(CloudResolveResult {
                    provider: "google_drive".into(),
                    original_url: url.into(),
                    requires_auth: false,
                    auth_hint: None,
                    files: vec![ResolvedCloudFile {
                        direct_url: confirmed_url.clone(),
                        filename: probe.as_ref().map(|p| p.suggested_filename.clone()).unwrap_or_else(|| filename_from_url(&confirmed_url, None)),
                        size_bytes: probe.as_ref().map(|p| p.total_bytes).unwrap_or(0),
                        supports_ranges: probe.as_ref().map(|p| p.supports_ranges).unwrap_or(true),
                        headers: hdrs,
                    }],
                });
            }
            return Ok(CloudResolveResult {
                provider: "google_drive".into(),
                original_url: url.into(),
                requires_auth: true,
                auth_hint: Some("Google returned an HTML/login page instead of the file. Update your Google Session Cookie or start the download in your browser with the Multron X Extension.".into()),
                files: vec![],
            });
        }
        let cd = resp.headers().get(header::CONTENT_DISPOSITION).and_then(|v| v.to_str().ok());
        let filename = filename_from_url(&final_url, cd);
        let size_bytes = resp.content_length().unwrap_or(0);
        return Ok(CloudResolveResult {
            provider: "google_drive".into(),
            original_url: url.into(),
            requires_auth: false,
            auth_hint: None,
            files: vec![ResolvedCloudFile {
                direct_url: final_url,
                filename,
                size_bytes,
                supports_ranges: true,
                headers: hdrs,
            }],
        });
    }

    // Case 0B: Google Drive Folder URL (/drive/folders/<ID>)
    if let Some(folder_id) = extract_gdrive_folder_id(url) {
        if let Some(acc) = account.filter(|a| a.auth_type == "oauth_token" || a.auth_type == "bearer") {
            let hdrs = build_headers_from_account(Some(acc));
            let auth_val = hdrs.authorization.clone().unwrap_or_default();
            let q = format!("'{folder_id}' in parents and trashed = false");
            let list_url = format!(
                "https://www.googleapis.com/drive/v3/files?q={}&fields=files(id,name,size,mimeType)&pageSize=100&supportsAllDrives=true&includeItemsFromAllDrives=true",
                url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>()
            );
            let resp = client.get(&list_url).header(header::AUTHORIZATION, &auth_val).send().await?;
            if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
                return Ok(CloudResolveResult {
                    provider: "google_drive".into(),
                    original_url: url.into(),
                    requires_auth: true,
                    auth_hint: Some("Google OAuth token is invalid/expired or lacks permission for this folder.".into()),
                    files: vec![],
                });
            }
            let val: Value = resp.json().await?;
            let mut files = Vec::new();
            if let Some(arr) = val.get("files").and_then(|v| v.as_array()) {
                for item in arr {
                    let mime = item.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
                    if mime == "application/vnd.google-apps.folder" {
                        continue;
                    }
                    if let Some(fid) = item.get("id").and_then(|v| v.as_str()) {
                        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("file.bin").to_string();
                        let size_bytes = item.get("size").and_then(|v| v.as_str()).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                        files.push(ResolvedCloudFile {
                            direct_url: format!("https://www.googleapis.com/drive/v3/files/{fid}?alt=media&supportsAllDrives=true"),
                            filename: name,
                            size_bytes,
                            supports_ranges: true,
                            headers: hdrs.clone(),
                        });
                    }
                }
            }
            return Ok(CloudResolveResult {
                provider: "google_drive".into(),
                original_url: url.into(),
                requires_auth: false,
                auth_hint: None,
                files,
            });
        }
        return Ok(CloudResolveResult {
            provider: "google_drive".into(),
            original_url: url.into(),
            requires_auth: true,
            auth_hint: Some("To list a Google Drive Folder by URL, select a Google OAuth Bearer Token account — OR open the folder in Chrome/Edge and click Download: the Multron X Browser Extension will automatically capture the folder ZIP!".into()),
            files: vec![],
        });
    }

    let (file_id, export_ext) = extract_gdrive_file_id(url)
        .ok_or_else(|| anyhow!("Could not extract Google Drive File ID from URL"))?;

    // Case 1: Google OAuth Bearer Token -> official Google Drive API v3 (works for private/shared files + supports Range!)
    if let Some(acc) = account.filter(|a| a.auth_type == "oauth_token" || a.auth_type == "bearer") {
        let hdrs = build_headers_from_account(Some(acc));
        let auth_val = hdrs.authorization.clone().unwrap_or_default();

        if let Some(ext) = export_ext {
            let mime = match ext {
                "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
                _ => "application/pdf",
            };
            let export_url = format!(
                "https://www.googleapis.com/drive/v3/files/{file_id}/export?mimeType={}",
                url::form_urlencoded::byte_serialize(mime.as_bytes()).collect::<String>()
            );
            return Ok(CloudResolveResult {
                provider: "google_drive".into(),
                original_url: url.into(),
                requires_auth: false,
                auth_hint: None,
                files: vec![ResolvedCloudFile {
                    direct_url: export_url,
                    filename: format!("{file_id}.{ext}"),
                    size_bytes: 0,
                    supports_ranges: false,
                    headers: hdrs,
                }],
            });
        }

        let meta_url = format!(
            "https://www.googleapis.com/drive/v3/files/{file_id}?fields=id,name,size,mimeType&supportsAllDrives=true"
        );
        let meta_resp = client
            .get(&meta_url)
            .header(header::AUTHORIZATION, &auth_val)
            .send()
            .await
            .context("Failed to reach Google Drive API")?;

        if meta_resp.status().as_u16() == 401 {
            return Ok(CloudResolveResult {
                provider: "google_drive".into(),
                original_url: url.into(),
                requires_auth: true,
                auth_hint: Some("Google OAuth token expired or invalid (401). Please refresh/update your token in Accounts.".into()),
                files: vec![],
            });
        }
        if meta_resp.status().as_u16() == 403 || meta_resp.status().as_u16() == 404 {
            return Ok(CloudResolveResult {
                provider: "google_drive".into(),
                original_url: url.into(),
                requires_auth: true,
                auth_hint: Some("Access denied (403/404): This Google account does not have permission for this file.".into()),
                files: vec![],
            });
        }
        if !meta_resp.status().is_success() {
            bail!("Google Drive API returned HTTP {}", meta_resp.status());
        }

        let meta: Value = meta_resp.json().await?;
        let name = meta.get("name").and_then(|v| v.as_str()).unwrap_or("gdrive_file.bin").to_string();
        let size_bytes = meta
            .get("size")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let media_url = format!(
            "https://www.googleapis.com/drive/v3/files/{file_id}?alt=media&supportsAllDrives=true"
        );

        return Ok(CloudResolveResult {
            provider: "google_drive".into(),
            original_url: url.into(),
            requires_auth: false,
            auth_hint: None,
            files: vec![ResolvedCloudFile {
                direct_url: media_url,
                filename: name,
                size_bytes,
                supports_ranges: true,
                headers: hdrs,
            }],
        });
    }

    // Case 2: Public link OR Google browser Cookie authentication
    let hdrs = build_headers_from_account(account);
    if let Some(ext) = export_ext {
        let base_kind = if url.contains("spreadsheets") {
            "spreadsheets"
        } else if url.contains("presentation") {
            "presentation"
        } else {
            "document"
        };
        let export_url = format!("https://docs.google.com/{base_kind}/d/{file_id}/export?format={ext}");
        return Ok(CloudResolveResult {
            provider: "google_drive".into(),
            original_url: url.into(),
            requires_auth: false,
            auth_hint: None,
            files: vec![ResolvedCloudFile {
                direct_url: export_url,
                filename: format!("{file_id}.{ext}"),
                size_bytes: 0,
                supports_ranges: false,
                headers: hdrs,
            }],
        });
    }

    let candidate_url = format!("https://drive.usercontent.google.com/download?id={file_id}&export=download&confirm=t");
    let mut req = client.get(&candidate_url);
    if let Some(c) = hdrs.cookie.as_deref() {
        req = req.header(header::COOKIE, c);
    }
    let resp = req.send().await.context("Failed to contact Google Drive")?;
    let final_url = resp.url().to_string();

    if final_url.contains("accounts.google.com") || resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
        return Ok(CloudResolveResult {
            provider: "google_drive".into(),
            original_url: url.into(),
            requires_auth: true,
            auth_hint: Some("This Google Drive file requires login/permission. Select or add a Google Account (OAuth Token or Browser Cookie) below.".into()),
            files: vec![],
        });
    }

    let ctype = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if !ctype.contains("text/html") {
        let cd = resp.headers().get(header::CONTENT_DISPOSITION).and_then(|v| v.to_str().ok());
        let filename = filename_from_url(&final_url, cd);
        let size_bytes = resp.content_length().unwrap_or(0);
        return Ok(CloudResolveResult {
            provider: "google_drive".into(),
            original_url: url.into(),
            requires_auth: false,
            auth_hint: None,
            files: vec![ResolvedCloudFile {
                direct_url: final_url,
                filename,
                size_bytes,
                supports_ranges: true,
                headers: hdrs,
            }],
        });
    }

    let html = resp.text().await.unwrap_or_default();
    if html.contains("accounts.google.com/ServiceLogin") || html.contains("Request access") {
        return Ok(CloudResolveResult {
            provider: "google_drive".into(),
            original_url: url.into(),
            requires_auth: true,
            auth_hint: Some("This Google Drive link is private or restricted. Authenticate with an authorized Google Account (OAuth Token or Cookie).".into()),
            files: vec![],
        });
    }

    if let Some(confirmed_url) = parse_gdrive_confirm_form(&html) {
        let probe = probe_url_with_headers(&confirmed_url, &client, &hdrs).await.ok();
        let filename = probe
            .as_ref()
            .map(|p| p.suggested_filename.clone())
            .unwrap_or_else(|| format!("{file_id}.bin"));
        let size_bytes = probe.as_ref().map(|p| p.total_bytes).unwrap_or(0);
        let supports_ranges = probe.as_ref().map(|p| p.supports_ranges).unwrap_or(true);
        return Ok(CloudResolveResult {
            provider: "google_drive".into(),
            original_url: url.into(),
            requires_auth: false,
            auth_hint: None,
            files: vec![ResolvedCloudFile {
                direct_url: confirmed_url,
                filename,
                size_bytes,
                supports_ranges,
                headers: hdrs,
            }],
        });
    }

    bail!("Could not resolve Google Drive file (link may be restricted, deleted, or quota-exceeded)")
}

async fn resolve_gofile(url: &str) -> Result<CloudResolveResult> {
    let parsed = url::Url::parse(url)?;
    let content_id = parsed
        .path_segments()
        .and_then(|mut s| s.rfind(|x| !x.is_empty()))
        .ok_or_else(|| anyhow!("Invalid GoFile URL"))?
        .to_string();

    let client = cloud_client()?;
    let acc_res: Value = client
        .post("https://api.gofile.io/accounts")
        .send()
        .await?
        .json()
        .await?;
    let token = acc_res
        .pointer("/data/token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Failed to create GoFile guest session"))?
        .to_string();

    let content_res: Value = client
        .get(format!("https://api.gofile.io/contents/{content_id}?wt=4fd6sg89d7s6"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .send()
        .await?
        .json()
        .await?;

    let mut files = Vec::new();
    let hdrs = RequestHeaders {
        cookie: Some(format!("accountToken={token}")),
        user_agent: Some(BROWSER_UA.into()),
        ..Default::default()
    };

    if let Some(children) = content_res.pointer("/data/children").and_then(|v| v.as_object()) {
        for (_k, item) in children {
            if item.get("type").and_then(|v| v.as_str()) == Some("file") {
                if let Some(link) = item.get("link").and_then(|v| v.as_str()) {
                    let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("gofile.bin").to_string();
                    let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                    files.push(ResolvedCloudFile {
                        direct_url: link.to_string(),
                        filename: name,
                        size_bytes: size,
                        supports_ranges: true,
                        headers: hdrs.clone(),
                    });
                }
            }
        }
    }

    Ok(CloudResolveResult {
        provider: "gofile".into(),
        original_url: url.into(),
        requires_auth: false,
        auth_hint: None,
        files,
    })
}

async fn resolve_wetransfer(url: &str) -> Result<CloudResolveResult> {
    let client = cloud_client()?;
    let page_resp = client.get(url).send().await.context("Failed to reach WeTransfer")?;
    let final_url = page_resp.url().to_string();
    let html = page_resp.text().await.unwrap_or_default();

    let parsed = url::Url::parse(&final_url)?;
    let segs: Vec<&str> = parsed.path_segments().map(|s| s.collect()).unwrap_or_default();
    // /downloads/<transfer_id>/<security_hash> or /downloads/<transfer_id>/<recipient_id>/<security_hash>
    let dl_idx = segs.iter().position(|&s| s == "downloads");
    let (transfer_id, recipient_id, security_hash) = match dl_idx {
        Some(i) if segs.len() >= i + 4 => (segs[i + 1], Some(segs[i + 2]), segs[i + 3]),
        Some(i) if segs.len() >= i + 3 => (segs[i + 1], None, segs[i + 2]),
        _ => bail!("Could not parse WeTransfer transfer ID and security hash from {}", final_url),
    };

    let csrf = html
        .find("name=\"csrf-token\"")
        .and_then(|pos| {
            let s = &html[pos..html.len().min(pos + 300)];
            parse_html_attr(s, "content")
        })
        .unwrap_or("");

    let mut payload = serde_json::json!({
        "security_hash": security_hash,
        "intent": "entire_transfer"
    });
    if let Some(rec) = recipient_id {
        payload["recipient_id"] = serde_json::json!(rec);
    }

    let api_url = format!("https://wetransfer.com/api/v4/transfers/{transfer_id}/download");
    let mut req = client
        .post(&api_url)
        .header(header::REFERER, &final_url)
        .header("x-requested-with", "XMLHttpRequest")
        .json(&payload);
    if !csrf.is_empty() {
        req = req.header("x-csrf-token", csrf);
    }

    let api_resp: Value = req
        .send()
        .await
        .context("WeTransfer API request failed")?
        .json()
        .await
        .context("Invalid JSON from WeTransfer API")?;

    let direct_link = api_resp
        .get("direct_link")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            let msg = api_resp.get("message").and_then(|v| v.as_str()).unwrap_or("Transfer expired or requires CAPTCHA/verification");
            anyhow!("WeTransfer did not return a direct link: {msg}")
        })?
        .to_string();

    let hdrs = RequestHeaders {
        user_agent: Some(BROWSER_UA.into()),
        ..Default::default()
    };
    let probe = probe_url_with_headers(&direct_link, &client, &hdrs).await.ok();
    let filename = probe
        .as_ref()
        .map(|p| p.suggested_filename.clone())
        .unwrap_or_else(|| format!("wetransfer_{transfer_id}.zip"));

    Ok(CloudResolveResult {
        provider: "wetransfer".into(),
        original_url: url.into(),
        requires_auth: false,
        auth_hint: None,
        files: vec![ResolvedCloudFile {
            direct_url: direct_link,
            filename,
            size_bytes: probe.as_ref().map(|p| p.total_bytes).unwrap_or(0),
            supports_ranges: probe.as_ref().map(|p| p.supports_ranges).unwrap_or(true),
            headers: hdrs,
        }],
    })
}

async fn resolve_sendgb(url: &str) -> Result<CloudResolveResult> {
    let client = cloud_client()?;
    let resp = client.get(url).send().await.context("Failed to reach SendGB")?;
    let final_url = resp.url().to_string();
    let html = resp.text().await.unwrap_or_default();

    let hdrs = RequestHeaders {
        referer: Some(final_url.clone()),
        user_agent: Some(BROWSER_UA.into()),
        ..Default::default()
    };

    // Look for direct download URLs or download form action in SendGB HTML
    let mut found_urls: Vec<String> = Vec::new();
    for needle in ["https://www.sendgb.com/download/", "https://sendgb.com/download/", "download.php?"] {
        let mut cursor = html.as_str();
        while let Some(pos) = cursor.find(needle) {
            let tail = &cursor[pos..];
            let end = tail.find(['"', '\'', ' ', '<', '>']).unwrap_or(tail.len().min(256));
            let cand = tail[..end].replace("&amp;", "&");
            let full = if cand.starts_with("http") {
                cand
            } else {
                format!("https://www.sendgb.com/{}", cand.trim_start_matches('/'))
            };
            if !found_urls.contains(&full) {
                found_urls.push(full);
            }
            cursor = &tail[end..];
        }
    }

    if found_urls.is_empty() {
        // Check if SendGB uses a form POST/GET
        if let Some(fpos) = html.find("download") {
            let _ = fpos;
        }
        bail!("Could not extract direct download link from SendGB (transfer may be expired, password-protected, or require clicking Download in browser with the Multron X Extension).");
    }

    let mut files = Vec::new();
    for dl_url in found_urls.into_iter().take(20) {
        let probe = probe_url_with_headers(&dl_url, &client, &hdrs).await.ok();
        let filename = probe
            .as_ref()
            .map(|p| p.suggested_filename.clone())
            .unwrap_or_else(|| filename_from_url(&dl_url, None));
        files.push(ResolvedCloudFile {
            direct_url: dl_url,
            filename,
            size_bytes: probe.as_ref().map(|p| p.total_bytes).unwrap_or(0),
            supports_ranges: probe.as_ref().map(|p| p.supports_ranges).unwrap_or(true),
            headers: hdrs.clone(),
        });
    }

    Ok(CloudResolveResult {
        provider: "sendgb".into(),
        original_url: url.into(),
        requires_auth: false,
        auth_hint: None,
        files,
    })
}

pub async fn resolve_cloud_url(url: &str, account: Option<&CloudAccount>) -> Result<CloudResolveResult> {
    let clean = url.trim();
    let provider = detect_provider(clean);

    match provider {
        "google_drive" => resolve_google_drive(clean, account).await,
        "wetransfer" => resolve_wetransfer(clean).await,
        "sendgb" => resolve_sendgb(clean).await,
        "gofile" => resolve_gofile(clean).await,
        "dropbox" => {
            let mut parsed = url::Url::parse(clean)?;
            let pairs: Vec<(String, String)> = parsed
                .query_pairs()
                .filter(|(k, _)| k != "dl")
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
            {
                let mut qp = parsed.query_pairs_mut();
                qp.clear();
                for (k, v) in pairs {
                    qp.append_pair(&k, &v);
                }
                qp.append_pair("dl", "1");
            }
            let direct = parsed.to_string();
            let hdrs = build_headers_from_account(account);
            let client = cloud_client()?;
            let probe = probe_url_with_headers(&direct, &client, &hdrs).await?;
            Ok(CloudResolveResult {
                provider: "dropbox".into(),
                original_url: clean.into(),
                requires_auth: false,
                auth_hint: None,
                files: vec![ResolvedCloudFile {
                    direct_url: probe.url,
                    filename: probe.suggested_filename,
                    size_bytes: probe.total_bytes,
                    supports_ranges: probe.supports_ranges,
                    headers: hdrs,
                }],
            })
        }
        "mediafire" => {
            let client = cloud_client()?;
            let hdrs = build_headers_from_account(account);
            let html = client.get(clean).send().await?.text().await?;
            let direct = extract_mediafire_direct_link(&html)
                .ok_or_else(|| anyhow!("Could not extract direct download link from MediaFire page"))?;
            let probe = probe_url_with_headers(&direct, &client, &hdrs).await?;
            Ok(CloudResolveResult {
                provider: "mediafire".into(),
                original_url: clean.into(),
                requires_auth: false,
                auth_hint: None,
                files: vec![ResolvedCloudFile {
                    direct_url: probe.url,
                    filename: probe.suggested_filename,
                    size_bytes: probe.total_bytes,
                    supports_ranges: probe.supports_ranges,
                    headers: hdrs,
                }],
            })
        }
        "pixeldrain" => {
            let parsed = url::Url::parse(clean)?;
            let id = parsed
                .path_segments()
                .and_then(|mut s| s.rfind(|x| !x.is_empty()))
                .ok_or_else(|| anyhow!("Invalid Pixeldrain URL"))?;
            let direct = format!("https://pixeldrain.com/api/file/{id}?download");
            let hdrs = build_headers_from_account(account);
            let client = cloud_client()?;
            let probe = probe_url_with_headers(&direct, &client, &hdrs).await?;
            Ok(CloudResolveResult {
                provider: "pixeldrain".into(),
                original_url: clean.into(),
                requires_auth: false,
                auth_hint: None,
                files: vec![ResolvedCloudFile {
                    direct_url: probe.url,
                    filename: probe.suggested_filename,
                    size_bytes: probe.total_bytes,
                    supports_ranges: probe.supports_ranges,
                    headers: hdrs,
                }],
            })
        }
        "onedrive" => {
            let mut direct = clean.to_string();
            if !direct.contains("download=1") {
                direct.push_str(if direct.contains('?') { "&download=1" } else { "?download=1" });
            }
            let hdrs = build_headers_from_account(account);
            let client = cloud_client()?;
            match probe_url_with_headers(&direct, &client, &hdrs).await {
                Ok(probe) => Ok(CloudResolveResult {
                    provider: "onedrive".into(),
                    original_url: clean.into(),
                    requires_auth: false,
                    auth_hint: None,
                    files: vec![ResolvedCloudFile {
                        direct_url: probe.url,
                        filename: probe.suggested_filename,
                        size_bytes: probe.total_bytes,
                        supports_ranges: probe.supports_ranges,
                        headers: hdrs,
                    }],
                }),
                Err(_) => Ok(CloudResolveResult {
                    provider: "onedrive".into(),
                    original_url: clean.into(),
                    requires_auth: true,
                    auth_hint: Some("OneDrive/SharePoint link may require an authorized Microsoft Cookie or Bearer Token.".into()),
                    files: vec![],
                }),
            }
        }
        _ => {
            let hdrs = build_headers_from_account(account);
            let client = cloud_client()?;
            match probe_url_with_headers(clean, &client, &hdrs).await {
                Ok(probe) => Ok(CloudResolveResult {
                    provider: "custom".into(),
                    original_url: clean.into(),
                    requires_auth: false,
                    auth_hint: None,
                    files: vec![ResolvedCloudFile {
                        direct_url: probe.url,
                        filename: probe.suggested_filename,
                        size_bytes: probe.total_bytes,
                        supports_ranges: probe.supports_ranges,
                        headers: hdrs,
                    }],
                }),
                Err(e) if e.to_string().contains("401") || e.to_string().contains("403") => Ok(CloudResolveResult {
                    provider: "custom".into(),
                    original_url: clean.into(),
                    requires_auth: true,
                    auth_hint: Some("Server returned 401/403. Select or add an Account (Basic Auth, Bearer Token, or Cookie).".into()),
                    files: vec![],
                }),
                Err(e) => Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_gdrive_id_variants() {
        assert_eq!(
            extract_gdrive_file_id("https://drive.google.com/file/d/1AbCdEfGhIjKlMnOpQrStUvWxYz/view?usp=sharing"),
            Some(("1AbCdEfGhIjKlMnOpQrStUvWxYz".into(), None))
        );
        assert_eq!(
            extract_gdrive_file_id("https://drive.google.com/open?id=1XYZ987"),
            Some(("1XYZ987".into(), None))
        );
        assert_eq!(
            extract_gdrive_file_id("https://docs.google.com/spreadsheets/d/1SheetID/edit"),
            Some(("1SheetID".into(), Some("xlsx")))
        );
    }

    #[test]
    fn test_parse_gdrive_confirm_form() {
        let html = r#"
        <html><body>
        <form id="download-form" action="https://drive.usercontent.google.com/download" method="get">
          <input type="hidden" name="id" value="1ABC">
          <input type="hidden" name="export" value="download">
          <input type="hidden" name="confirm" value="t">
          <input type="hidden" name="uuid" value="u-123">
        </form>
        </body></html>
        "#;
        let url = parse_gdrive_confirm_form(html).unwrap();
        assert!(url.contains("id=1ABC"));
        assert!(url.contains("confirm=t"));
        assert!(url.contains("uuid=u-123"));
    }
}
