# Multron X — Phase 2: Unified System Architecture

## 1. High-Level Design
Multron X combines **Conflux's multi-interface Windows networking & HTTP Range chunk bonding** with **Multron Download Manager's universal media (`yt-dlp` / `ffmpeg`), BitTorrent (`librqbit`), and browser extension ecosystem** inside a unified **Tauri v2 + Rust + React/TypeScript + SQLite** desktop application.

```
+-------------------------------------------------------------------+
|                     React + TypeScript Dark-Glass UI               |
|  Dashboard | Downloads | Video | Torrents | Network | Ext | Set.   |
+-------------------------------------------------------------------+
                                  | Tauri IPC (invoke + emit events)
+-------------------------------------------------------------------+
|                    Rust Core (src-tauri/src)                       |
|  +-------------+   +---------------+   +------------------------+ |
|  |  /scheduler |-->|  /downloader  |-->|       /network         | |
|  |  (Queues,   |   | (HTTP Range,  |   | (Win32 IpHelper/NDIS,  | |
|  |  Priorities,|   |  Pause/Resume,|   |  Adapter Classification| |
|  |  Failover)  |   |  Sparse Write)|   |  Real Speed Counters,  | |
|  +-------------+   +---------------+   |  local_address Binding)| |
|         |                              +------------------------+ |
|         +---------> /media (yt-dlp + ffmpeg + deno)               |
|         +---------> /torrent (librqbit v9 + interface bind)       |
|         +---------> /database (SQLite WAL: tasks, chunks, history)|
|         +---------> /api + /browser (Axum 127.0.0.1 + Auth Token) |
+-------------------------------------------------------------------+
                                  ^
                                  | HTTPS/HTTP + Bearer Token / Native Msg
+-------------------------------------------------------------------+
|         MV3 Browser Extension (Chrome / Edge / Brave / Firefox)   |
+-------------------------------------------------------------------+
```

## 2. Module Responsibilities

1. **`/network` (Multi-Internet Engine)**
   - Enumerates Windows network adapters via `GetAdaptersAddresses` (`Win32_NetworkManagement_IpHelper`) and reads real interface byte counters via `GetIfEntry2` (`MIB_IF_ROW2`).
   - Classifies adapters: `Ethernet`, `WiFi`, `UsbTethering`, `Virtual` (Hyper-V/WSL/VPN/Docker), `Other`.
   - Builds per-adapter `reqwest::Client` instances bound to each adapter's local IPv4 address (`ClientBuilder::local_address`).
   - Tracks real-time RX/TX bytes/sec per adapter and supports enabling/disabling adapters + automatic vs manual selection.

2. **`/downloader` (Direct & Multi-Adapter HTTP Engine)**
   - Probes URLs (`HEAD` / `GET Range: bytes=0-0`) for `total_bytes`, `supports_ranges`, `ETag`, `Last-Modified`, and sanitized filename.
   - When `supports_ranges == true` and multiple adapters are enabled: leases speed-proportional byte ranges (`SegmentScheduler`, `1 MiB`–`16 MiB` blocks, `PIECE_TARGET = 4s`, tail stealing, circuit breaker after `3` consecutive adapter errors) across bound adapter clients.
   - When `supports_ranges == false` (single-stream or IP-locked URLs): runs safely on the highest-priority healthy adapter without faking aggregation.
   - Writes atomically with sparse pre-allocation / random-access `Seek + Write`, SHA-256 verification, and crash-safe resume metadata in SQLite + `.mx.resume` sidecar.

3. **`/media` (yt-dlp + FFmpeg Extraction)**
   - Locates or auto-provisions `yt-dlp` and `ffmpeg` into `%LOCALAPPDATA%\MultronX\tools\`.
   - Extracts metadata, thumbnails, formats (video+audio, video-only, audio-only), playlists, and subtitles via `yt-dlp --dump-json`.
   - Downloads selected streams (merging with `ffmpeg` when needed) with live progress streaming and optional interface routing where `yt-dlp --source-address` is applicable.

4. **`/torrent` (BitTorrent via `librqbit v9`)**
   - Supports magnet links and `.torrent` files, DHT, UPnP, uTP, selective file priority, sequential download mode, and fastresume persistence.
   - Supports binding the torrent `Session` to a chosen network adapter (`bind_device_name`) and honestly reports the bound interface (since `librqbit` manages peer sockets inside one `Session`).

5. **`/scheduler`**
   - Coordinates active concurrency, per-host connection caps, duplicate URL prevention, download priorities (`High`, `Normal`, `Low`), pause/resume/cancel, and automatic adapter failover reassignment.

6. **`/database` (SQLite WAL)**
   - Tables: `downloads`, `download_chunks`, `adapters`, `settings`, `history`.
   - Crash-safe recovery: active downloads interrupted on crash automatically transition to `Paused` (resumable) on next launch.

7. **`/api` & `/browser` (Secure Local Bridge + MV3 Extension)**
   - `axum` server bound strictly to `127.0.0.1` on port `47890` (configurable).
   - Protected by a randomly generated 32-byte hex bearer token stored locally + `Origin` check (`chrome-extension://`, `moz-extension://`, `edge-extension://`).
   - Supports single URL, batch URLs, media capture, and status queries.
