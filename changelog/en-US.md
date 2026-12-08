# Changelog (en-US)

This file records changes to Desk Pet, following the [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) style.

Version records are maintained from 0.2.0 onwards; for 0.1.x and earlier versions only a mainline summary is kept.

## [Unreleased]

### Added

- Dictation input fallback (`src/lib/dictation.ts`): when macOS dictation / AI synthesized input reaches WKWebView as a whole-utterance keydown, take over the insertion manually so the text lands in the input box; normal typing and IME are unaffected. Also documented: system dictation (double-Fn) only activates for bundled .app apps — the raw `tauri dev` binary (bundleID=NULL) cannot trigger it, a dev-mode limitation (see `docs/development.md`).
- System monitor history playback: background sampling every 30s into SQLite with 30-day retention; the Toolbox "System Monitor → History" page supports range queries (1h / 6h / 24h / 7d / 30d) and a top-apps memory snapshot at a given timestamp.
- File lock tool: find processes holding a file or directory, with the ability to terminate them.
- Port tools: local network connections (TCP + UDP, filter by port, terminate owning processes) plus a TCP connect port scanner (IP ranges / port lists, live progress, stop mid-scan, open-only filter).
- Top apps by CPU: per-app aggregated CPU usage ranking (Toolbox monitor page).
- Built-in MCP server: standalone `desk-pet-mcp` binary that lets local AI clients query system state read-only over stdio JSON-RPC (live sampling / memory top / CPU top / disk space); off by default and never exposes clipboard, favorites, chats, or other private data.
- `PRIVACY.md` privacy policy (Chinese and English).
- Roadmap (`docs/roadmap.md`) and changelog documentation (`changelog/zh-CN.md`, `changelog/en-US.md`).
- Release artifact size gate: CI validates each platform's installer size after build (baseline = v0.1.39 actual sizes ×1.15, see `scripts/artifact-size-budget.json`), failing the build when exceeded to prevent silent dependency bloat; the size table is written to the job summary and appended to the Release notes (inspired by WallpaperRust's CI size gate).
- Release secrets scan (inspired by Pane's forbidden-scan): before uploading, CI unpacks installers/update bundles and scans them with dual latin-1 + UTF-16LE decoding to prevent encoding-based evasion (`scripts/scan-release.py`); rules in `scripts/secret-scan-rules.txt` (GitHub/AI vendor/cloud tokens, private keys) fail the build on any hit; known false positives go into `scripts/secret-scan-allow.txt` (matched within ±64 chars of the hit).
- Self performance measurement (inspired by Pane's measure-* scripts): `scripts/measure-app.py` samples cold start (LaunchServices launch → process visible → CPU settle) and idle RSS/CPU, recorded automatically to the job summary by the macOS release CI; trend-only, not a gate.

### Fixed

- The release CI size-gate step now invokes `python` on Windows runners (the `python3` alias is not guaranteed on the Windows image).
- Hardened model download defenses (`crates/deskpet-embed/src/download.rs`): per-file 256MB cap double-checked (HEAD precheck + streaming tally), byte-count vs. probed-size consistency check to keep truncated weights out, RAII guard that removes the `.part` file on every failure path (previously only the cancel branch cleaned up — write failures such as a full disk left dirty files), and startup GC of stale crash-leftover `.part` files (>1h).

## [0.1.x] Mainline summary (0.1.1 – 0.1.39, Oct 2026 – Dec 2026)

The 0.1.x series shipped 39 releases; the following is a mainline summary rather than a per-version list.

### Added

- Desktop pet and main panel: frameless transparent always-on-top sprite, position memory, click-to-expand panel, system tray, global shortcuts, single instance, and autostart.
- Eight main-panel tabs: AI access, clipboard, stash (with notes), toolbox, quick launcher, pomodoro, account, and settings.
- Toolbox with tool registry architecture: QR code, Base64, DES encryption, image compression, disk cleanup, document conversion, system monitor, text diff, code formatter, and more.
- Standalone windows: disk analyzer (treemap), gallery (EXIF / dedup / tags), document manager, HTTP requests, text diff, floating monitor bar, status popover, and uninstall-leftover prompt.
- Quick launcher: apps / URLs / commands with pinyin search and launch-history-weighted ranking.
- Account and cloud sync: phone-number sign-up / login; favorites and clipboard cloud sync (incremental pull + tombstones + LWW merge).
- gRPC bidirectional-stream real-time channel: device registration, heartbeat, task dispatch, push messages, and login binding.
- Quick search: Spotlight-style global search window aggregating launcher items / apps / tools / favorites / clipboard history / documents / images, with pinyin fuzzy matching and optional title semantic search.
- AI access: OpenAI-compatible streaming chat, function-calling agent loop, built-in tools, and external MCP tools (stdio / HTTP).
- Release and auto-update pipeline: multi-platform GitHub Actions builds, Tauri updater signed updates, and the hub release API.

### Fixed

- Multiple release-pipeline fixes: hub upload timeout and false-success guards, manifest URL normalization, NSIS installer icon, etc.
- Fixes for macOS full-disk-access guidance for disk scanning and gRPC connections while logged out.
