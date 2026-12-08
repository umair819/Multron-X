# Multron X

**One Downloader. Every Platform. Every Connection.**

Multron X is a free, open-source (`GPL-3.0-or-later`), local-first Windows desktop download manager combining multi-interface network bonding (`Conflux` architecture) with universal direct, media (`yt-dlp` / `ffmpeg`), and BitTorrent (`librqbit`) downloading (`Multron Download Manager` architecture).

- **100% Local & Independent:** No subscriptions, no license keys, no telemetry, and no mandatory cloud accounts.
- **Multi-Internet Engine:** Detects Ethernet, Wi-Fi, and USB Tethering adapters, monitors real OS interface speeds (`GetIfEntry2`), and distributes HTTP `Range` (`206`) chunks across enabled adapters with automatic failover.
- **Universal Downloader:** Direct HTTP/HTTPS multi-connection downloads with pause/resume & SHA-256 verification, social media extraction via `yt-dlp`, and BitTorrent via `librqbit`.
- **Browser Extension:** MV3 extension (`extension/`) for Chrome, Edge, Brave, and Firefox communicating over a local Bearer-token-authenticated bridge (`127.0.0.1:47890`).

---

## Build From Source (Corresponding Source)

### Prerequisites
- Rust (`1.85+`) & Cargo
- Node.js (`18+`) & npm
- Optional runtime tools: `yt-dlp` and `ffmpeg` (can also be installed from inside the Video Downloader tab)

### Commands
```powershell
npm install
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
npm run tauri build
```

---

## License & Attribution
- Developed by **[TechBrain](https://tech-brain.duckdns.org/)**.
- Licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [LICENSE](LICENSE).
- Third-party attributions & dependency audit: [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) and [LICENSING_AUDIT.md](LICENSING_AUDIT.md).
- Multron X is an independent derivative project and is not an official build of the Multron Community.
