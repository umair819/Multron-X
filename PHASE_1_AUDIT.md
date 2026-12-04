# Multron X — Phase 1: Repository Audit Report

**Repositories Audited (Read-Only):**
- **Conflux** (`v0.5.4`) — `https://github.com/manjeet2k/conflux` → `sources/conflux`
- **Multron Download Manager** (`v1.0.9`) — `https://github.com/Multron-Community/Multron-Download-Manager` → `sources/multron-download-manager`

---

## 1. Architecture Comparison

| Dimension | Conflux (`v0.5.4`) | Multron Download Manager (`v1.0.9`) |
|---|---|---|
| **Language / Runtime** | Rust (`edition = "2021"`) + Tokio (`1.43`) | Rust (`edition = "2021"`, `rust-version = "1.85"`) + Tokio (`1`) |
| **Desktop Shell** | Tauri v2 (`crates/conflux-desktop`) | Tauri v2 (`src-tauri`) |
| **Frontend Stack** | React 19 + TypeScript + Fluent UI (`@fluentui/react-components`) + Vite 8 | Svelte 5 + TypeScript + Tailwind CSS v4 + Vite 8 |
| **Workspace Layout** | Cargo Workspace (`conflux-core`, `conflux-cli`, `conflux-desktop`) | Single Cargo Crate (`multron_lib`) + `frontend/` + `extension/` |
| **HTTP Client** | `reqwest 0.12` (`rustls-tls`, `stream`) with per-adapter `local_address(IpAddr)` binding | `reqwest 0.13` (`stream`, `json`, `socks`) |
| **Download Engine** | `conflux-core/src/engine.rs` + `segment.rs`: dynamic block leasing (`1 MiB`–`16 MiB` blocks, up to `8,192` blocks), speed-weighted piece sizing (`PIECE_TARGET = 4s`), tail stealing (`MIN_STEAL_GAIN = 1s`), sparse file writer, `.conflux.resume` sidecar | `src-tauri/src/engine/mod.rs`: work-stealing multi-connection segments (`MIN_SPLIT = 256 KiB`, `MIN_STEAL = 64 KiB`), bandwidth limiter (`limiter.rs`), no per-adapter IP binding |
| **Multi-Interface Bonding** | **Core strength.** Windows `IpHelper`/`WinSock` adapter enumeration (`adapter.rs`), virtual/VPN/loopback filtering, gateway detection, per-adapter failure circuit breaker (`MAX_CONSECUTIVE_ADAPTER_FAILURES = 3`), live adapter hot-plug watcher (`watcher.rs`) | Not supported (only single `bind_interface` string on `librqbit` torrent sessions) |
| **Media Extraction** | None | `media.rs` + `resolver.rs` + `providers.rs`: `yt-dlp`, `ffmpeg`, `deno` managed auto-install/update, quality/audio/playlist/subtitle/thumbnail extraction |
| **Torrents** | None | `torrent.rs`: `librqbit v9` (`Session`, DHT, UPnP, uTP, LSD, selective files, sequential mode, fastresume, trackers/scrape) |
| **Browser Integration** | `browser_bridge.rs` (Native Messaging + `conflux://` protocol) + MV3 extension (`extensions/conflux-browser`) | `bridge.rs` (`axum 0.8` local HTTP server + `tokio-tungstenite` WS) + `nativehost.rs` + MV3 extension (`extension/`) with content script (`content.js`) |
| **Archive / Extras** | SHA-256 checksums (`checksum.rs`) | `archive.rs`, `remote_archive/`, `zip`, `sevenz-rust2`, `unrar-ng`, `tar`, `cloudscan.rs`, `rss.rs`, `clipboard.rs`, `clicknload.rs` |

---

## 2. Reusable Module Inventory

### From Conflux (`MIT OR Apache-2.0`)
1. **`conflux-core/src/adapter.rs`** — Windows `GetAdaptersAddresses` enumeration (`IpHelper`), interface IP/gateway/virtual-adapter classification, `build_bound_http_client(ip)` (`reqwest::ClientBuilder::local_address`).
2. **`conflux-core/src/segment.rs` & `chunk.rs`** — Speed-proportional piece scheduler (`piece_bytes_for`, `SegmentScheduler`), tail stealing, `Retry-After` throttle handling.
3. **`conflux-core/src/engine.rs`, `writer.rs`, `resume.rs`, `watcher.rs`, `checksum.rs`** — Multi-adapter HTTP Range download engine, sparse random-access file writer, atomic resume sidecars, live adapter disconnect/reconnect watcher.
4. **`conflux-desktop/src/diagnostics.rs`, `adapter_updates.rs`** — Adapter throughput diagnostics and live UI update channel.

### From Multron Download Manager (`GPL-3.0-or-later`)
1. **`src-tauri/src/media.rs`, `resolver.rs`, `providers.rs`** — Full `yt-dlp` + `ffmpeg` + `deno` pipeline (auto-provisioning, quality/audio/subtitle/playlist/thumbnail extraction).
2. **`src-tauri/src/torrent.rs`, `trackers.rs`, `ipfilter.rs`** — `librqbit v9` torrent engine (magnet/torrent file, DHT, sequential, selective file priority, fastresume).
3. **`src-tauri/src/bridge.rs`, `nativehost.rs`, `browserjobs.rs` + `extension/`** — `axum` local API bridge + Chrome/Edge/Brave/Firefox MV3 extension + YouTube/media detection content scripts.
4. **`src-tauri/src/archive.rs`, `clipboard.rs`, `engine/limiter.rs`** — Archive extraction, clipboard monitor, token-bucket rate limiter.

---

## 3. Dependency Compatibility Report

| Crate / Tool | Conflux | Multron | Integration Resolution |
|---|---|---|---|
| **Tauri** | `v2` (`tauri-plugin-updater` vendored) | `v2` (`~2.12.6`) | Use Tauri v2 unified binary (`multron-x`). |
| **`reqwest`** | `0.12` (`rustls-tls`) | `0.13` (`stream`, `json`, `socks`) | **Conflict:** Two major `reqwest` versions (`0.12` vs `0.13`). Align `conflux-core` adapter-bound HTTP client to `reqwest 0.13` (or keep `conflux-core` isolated as a workspace crate while sharing Tokio `1` + `rustls 0.23`). Aligning on `reqwest 0.13` avoids duplicate TLS stacks. |
| **`windows` / `windows-sys`** | `windows 0.62.2`, `windows-sys 0.61` | `windows 0.62`, `windows-sys 0.60` | Align `windows-sys` to `0.61` across workspace (or isolate in `conflux-core` crate). |
| **`tokio` / `serde` / `sha2` / `anyhow`** | `1.43` / `1.0` / `0.10` / `1.0` | `1` / `1` / `0.10` / `1` | Fully compatible. |
| **Frontend** | React 19 + Fluent UI | Svelte 5 + Tailwind v4 | **Conflict:** Different UI frameworks. Build unified **Multron X** dark-glass UI cleanly on **React + TypeScript + Tailwind** (or Svelte 5) communicating with unified Tauri commands + SQLite persistence (`rusqlite` / `sqlx`). |
| **`yt-dlp` / `ffmpeg`** | Not installed in system PATH | Auto-downloaded/managed in `media.rs` | Reuse Multron's managed `yt-dlp` + `ffmpeg` downloader/locator with fallback to PATH. |

---

## 4. Licensing Assessment

- **Conflux:** Dual-licensed **`MIT OR Apache-2.0`** (permissive; GPL-3.0 compatible). Must preserve Conflux copyright notice (`Manjeet Singh`) and `LICENSE-MIT` / `LICENSE-APACHE` in `THIRD_PARTY_LICENSES.md`.
- **Multron Download Manager:** Licensed **`GPL-3.0-or-later`** with **`LICENSE-EXCEPTION.md`** (GPL Section 7 additional permission for `unrar-ng`, plus **Name & Logo Trademark Clause**: *"A modified version that you distribute must use a different name and logo, so that people are not misled about who made it."*).
- **Combined Result (`Multron X`):**
  - Combined project **must be distributed under `GPL-3.0-or-later`**, preserving original copyright attributions for both Conflux and Multron Community.
  - Because `LICENSE-EXCEPTION.md` restricts official Multron branding, **Multron X** uses a distinct app name (**Multron X**), distinct branding/icon, and clear attribution in `LICENSE` & `THIRD_PARTY_LICENSES.md`.

---

## 5. Integration Challenges & Technical Realities

1. **True Bandwidth Aggregation vs. Multi-Connection HTTP Range Splitting:**
   - Binding `reqwest::Client::local_address(adapter_ip)` forces each TCP socket through a specific Windows network adapter (Ethernet, Wi-Fi, USB tethering).
   - **Throughput gain works** when the remote server supports HTTP `Range` (`206 Partial Content`) and allows multiple concurrent connections per client/IP.
   - **Limitation:** Single-stream connections (servers returning `200 OK` without `Accept-Ranges: bytes`, or strict per-IP/session CDN tokens bound to one source IP) **cannot** be split across multiple source IPs without a remote bonding proxy/tunnel (e.g., MPTCP/VPN). Multron X will detect `supports_ranges` up front, run multi-adapter bonding when supported, and cleanly fall back to the fastest healthy adapter for single-stream/IP-locked URLs — never faking combined speeds.
2. **`librqbit` Torrent Multi-Adapter Support:**
   - `librqbit v9` accepts a single `bind_device_name` / `listen_addr` per `Session`. It does **not** natively bind individual peer TCP/uTP sockets within one `Session` to different local adapter IPs.
   - **Practical Approach:** Support explicit adapter selection (`bind_device_name`) for torrent sessions, monitor per-adapter traffic, and investigate/implement multi-session or socket-level routing where feasible while accurately reporting the active adapter(s) used.
3. **Browser Extension Security:**
   - Multron's `axum` local HTTP bridge (`127.0.0.1`) + Conflux's Native Messaging both work across Chrome/Edge/Brave/Firefox; securing the local HTTP API with a per-install bearer token + strict `Origin` validation prevents CSRF from arbitrary web pages.
4. **SQLite Persistence:**
   - Neither Conflux (JSON history) nor Multron (JSON state) uses SQLite yet; adding SQLite (`rusqlite` with `bundled` feature) gives crash-safe transactional history, chunk state, and adapter analytics.
