# Multron X — Licensing & Commercial Independence Audit

**License:** `GPL-3.0-or-later` (see [LICENSE](LICENSE))  
**Status:** Verified Compliant & 100% Independent

---

## 1. Commercial Independence Verification

Multron X is a **100% free, open-source, locally executing desktop application**:
- **No subscriptions or paywalls:** Zero account sign-in, trial timers, or recurring payment checks exist in `src-tauri/` or `src/`.
- **No license keys or activation gates:** All features (multi-adapter HTTP Range downloads, `yt-dlp`/`ffmpeg` media extraction, `librqbit` torrents, network adapter controls, and browser extension integration) work immediately without activation.
- **No artificial download restrictions:** No speed throttling, connection paywalls, or file-count caps.
- **No proprietary cloud dependencies:** Multron Download Manager's optional `Multron Cloud` malware-scanning client (`cloudscan.rs`) and `unrar-ng` were **excluded**. Core downloading, SQLite persistence, SHA-256 verification, and extension pairing run **100% locally** on `127.0.0.1`.
- **Independent Branding:** Uses the distinct **Multron X** name and custom icon (`src-tauri/icons/`) in compliance with `sources/multron-download-manager/LICENSE-EXCEPTION.md` Name & Logo rules.

---

## 2. Third-Party Dependency License Audit

### Rust Dependencies (`cargo metadata`, 0 unspecified crates)
All transitive Rust dependencies are FOSS and GPL-3.0-compatible:
- `MIT OR Apache-2.0` / `Apache-2.0 OR MIT` / `MIT/Apache-2.0`: **347 crates** (`tokio`, `reqwest`, `axum`, `tauri`, `serde`, `serde_json`, `sha2`, `windows-sys`, `rusqlite`, etc.)
- `MIT`: **159 crates**
- `Apache-2.0` / `Apache-2.0 WITH LLVM-exception`: **24 crates**
- `Zlib` / `Zlib OR Apache-2.0 OR MIT` / `MIT OR Apache-2.0 OR Zlib`: **28 crates**
- `Unicode-3.0` / `(MIT OR Apache-2.0) AND Unicode-3.0`: **19 crates**
- `Unlicense OR MIT` / `Unlicense/MIT`: **17 crates**
- `BSD-2-Clause` / `BSD-3-Clause` / multi-license BSD: **12 crates**
- `MPL-2.0`: **5 crates**
- `ISC` / `CDLA-Permissive-2.0` / `CC0-1.0` / `0BSD`: **9 crates**
- `GPL-3.0-or-later`: **1 crate** (`multron-x`)
- **Excluded:** `unrar-ng` (UnRAR non-free restriction avoided completely).

### Frontend Dependencies (`node_modules`, 86 packages)
- `MIT`: **67 packages** (`react`, `react-dom`, `tailwindcss`, `vite`, `@tauri-apps/api`, etc.)
- `ISC`: **6 packages** (`lucide-react`, etc.)
- `Apache-2.0` / `Apache-2.0 OR MIT` / `MIT OR Apache-2.0`: **9 packages**
- `MPL-2.0`: **2 packages**
- `BSD-3-Clause`: **1 package**
- `BlueOak-1.0.0`: **1 package**
- `CC-BY-4.0`: **1 package**

### External CLI Tools (Optional / User-Invoked)
- **`yt-dlp`** (`Unlicense`): Executed as a separate subprocess (`media/mod.rs`); optional 1-click download from `yt-dlp/yt-dlp` GitHub Releases.
- **`ffmpeg`** (`LGPL-2.1-or-later` / `GPL-2.0-or-later` depending on build): Executed as an external subprocess when present on `PATH` or in `%LOCALAPPDATA%\MultronX\tools\`.

---

## 3. GPL-3.0-or-later Distribution Obligations

When distributing binaries (such as `Multron X_0.1.0_x64-setup.exe` or `multron-x.exe`):
1. Include `LICENSE` (GPL-3.0 text) and `THIRD_PARTY_LICENSES.md` with every distribution.
2. Provide the complete **Corresponding Source** (this repository's `src/`, `src-tauri/`, `extension/`, `package.json`, `Cargo.toml`, and build instructions in `README.md`) under `GPL-3.0-or-later`.
3. Preserve upstream copyright notices for **Conflux** (Manjeet Singh, `MIT OR Apache-2.0`) and **Multron Community** (`GPL-3.0-or-later`).
