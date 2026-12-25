# Changelog (en-US)

This file records changes to Desk Pet, following the [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) style.

Version records are maintained from 0.2.0 onwards; for 0.1.x and earlier versions only a mainline summary is kept.

## [Unreleased]

### Added

- Added a local "Schedule" panel (`schedule_entry` SQLite table): day view, create/edit/delete, all-day or timed entries, reminders (at time / 5/10/30/60 min / 1 day before), and done status toggle; due reminders are polled every 30s while the app runs and delivered via system notification + notify overlay, with a startup catch-up scan (`schedule_*` commands).
- The disk analyzer gains a read-only "System space" section showing local Time Machine snapshot count (`tmutil`) with a pointer to System Settings.
- App cache cleanup: a declarative spec scans caches of AI tools and editors (Claude Code, Codex, Cursor, VS Code, Windsurf, Zed), cleaning only whitelisted cache names and never blacklisted folders (logins / sessions / backups), with path ownership re-validated before deletion; new "App caches" card on the cleanup page.
- Disk cleanup improvements: new macOS junk rules (iOS backups, Xcode archives, simulator runtimes, Mail downloads) including extra scan roots inside pruned folders; deep/quick scan tiers with stage timings and a per-category summary; scan sessions kept for 60 minutes (up to 4) with a paged candidate command.
- The disk analyzer gains space-change analysis: save directory snapshots (latest 3) and compare them with the current scan, ranked as significant / fast / minor / decreased / new with paged drill-down; plus a large-files sidebar (≥10 MB, up to 200) and an "up one level" breadcrumb button.
- A visible one-time warning when the Trash is unreadable (Full Disk Access missing) instead of silently doing nothing.
- More reliable uninstall-leftover prompt: watches `~/.Trash` plus each volume's `.Trashes/<uid>`; handled apps are persisted in `uninstall_handled.json`, so apps trashed while Desk Pet was not running get a prompt at next start, and an app leaving Trash prompts again if deleted later.
- Disk cleanup gains "Quick clean": one click scans your home folder and auto-selects Rust `target` build dirs, caches, and all logs (`.log` files + `Logs` folders, with the log age set to "all"), then opens the review sheet; it still goes through the removal guardrails with trash as the default mode, and each of the three categories can be toggled (`CleanupTool.vue`). The page is now just Quick clean plus a "Deep analysis & clean" entry: the manual scan UI (root / volume picker / log age / filtered result list) was removed, and the bottom button opens the standalone disk analyzer.
- Media processing tool and standalone window (`media`, 900×640): one-click ffmpeg detect / Homebrew install with live logs; video audio extraction (lossless copy / MP3 / WAV, cancellable, reveal output); whisper.cpp local speech-to-text (on-demand `base`/`small`/`turbo`/`medium` models, HF mirror, model deletion, ffmpeg preprocessing to 16kHz WAV, live incremental text and copy result); text-to-speech (macOS `say` voices with filtering / rate / preview & save, Microsoft Edge TTS with 11 neural voices, speed 0.5–2.0, preview & save); reachable from Toolbox "Media processing" and the command palette.
- Generic disk analysis backend (`disk_analysis_cmds`): single-pass walk of any directory reporting total size / large files / old files; 10-minute result snapshots with cancellation; dedicated SSE endpoint `/analysis/events/<job>`; `disk_analysis_plan` / `disk_analysis_delete` only accept entries from that snapshot and reuse the cleanup module's removal guardrails and delete events (not yet wired to a panel UI).
- Command palette (`Cmd/Ctrl+Shift+P` in the expanded panel): overlay command list filtered by prefix / substring / keywords; switch views, collapse panel, switch theme, control Pomodoro, clear clipboard history, open quick search, open any Toolbox tool, check for updates, quit; arrow keys to select, Enter to run, Esc to close (`src/components/layout/CommandPalette.vue`).
- Navigation layout editor: enter edit mode from the header button, drag to reorder, click to hide, restore hidden tabs or reset; always keeps at least one visible tab; order and hidden list persisted in `localStorage` under `panel.navLayout`.
- UI scale: new 80%–150% slider in Settings → Appearance (`settings.ui_scale`, default 100%); the panel content layer is CSS-zoomed with compensated width/height while the shell (radius / shadow / position) stays unscaled; standalone windows do not follow; `ConfigStore` syncs `--dp-ui-zoom`.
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
- VirusTotal scanning (inspired by rustyfiles): `scripts/virustotal_scan.py` + reusable workflow `.github/workflows/virustotal.yml` upload .dmg/.exe/.msi installers during release and append the report to the Release notes under a `virustotal` section; SHA-256 hits reuse existing reports, free-tier throttling at 16s/request, files >32MB go through the large-file upload endpoint; scan failures do not block the release (AV false positives are common — transparency over gating), and a missing `VT_API_KEY` skips the step silently.
- Release notes section maintenance: `scripts/relnotes.py` provides a shared marker-section module (size-report / virustotal) so each script replaces only its own section without clobbering others; `scripts/append_release_sizes.py` was refactored onto it (the original `split(marker)[0]` write-back truncated later sections).
- Release build cache warmup (inspired by rustyfiles): `.github/workflows/cache.yml` produces dependency caches on main (macOS arm64/x64 + Windows x64 matrix, placeholder `dist/` for tauri codegen), `lookup-only` short-circuits on hit; release.yml now reuses them read-only (`rust-cache` with `save-if: false`), so tagged releases no longer rebuild every platform from scratch for 10+ minutes.
- All GitHub Actions in release workflows are pinned to commit SHAs (floating tags can be repointed externally — supply-chain hardening); `Cargo.toml` gains a `[profile.fast]` (inherits release, LTO off, codegen-units=16) for fast local iteration.
- Engineering conventions gain an "honesty about changes and verification" section (`AGENTS.md`): reproduce or measure before fixing and state the cause, state explicitly what was not verified, and triage test failures on a clean baseline first.
- Quick Search inline answers (inspired by Pane's inline answers): typing an arithmetic expression, unit conversion (length, mass, data, time, temperature), a timestamp/date, or a hex color shows an instant answer card at the top of the result list — Enter copies it (`src/lib/inlineAnswer.ts`, safe recursive-descent evaluation with no eval, fully offline).
- New Toolbox "Generate & Convert" collection and Codec expansion: "Generate & Convert" (`devkit`) merges Hash Check (Rust streaming single-pass MD5/SHA-1/SHA-256/BLAKE3 with expected-value verification), Password Generator (crypto random, configurable charset/length, entropy strength hint), UUID Generator (batch v4 / time-ordered v7), and Timestamp Convert (live clock, auto seconds/ms detection, local/UTC/ISO/relative) into one tabbed tool; URL Codec (with query-param parsing) joined the "Codec" tool as a third tab (Base64 / URL / DES).
- Password vault (MVP): new "Passwords" tab in the panel — local account/password management (entry CRUD / categories / search / favorites / password generator); copying a password bypasses clipboard history and auto-clears the clipboard after 20s by default; export/import uses passphrase-encrypted backups (PBKDF2-HMAC-SHA256 210k iterations + AES-256-GCM, unrecoverable without the passphrase); Chrome/Edge password CSV import is supported. Security boundary stated honestly: locally only the password field is AES-256-GCM encrypted and the key lives on the same machine (light obfuscation — deters casual snooping, not full-disk data theft); see `docs/feature-passwords.md`.
- Password vault multi-kind entries: six kinds (website / server / database / payment / secure note / WiFi); kind-specific plaintext fields (host / port / database name / SSID, etc.) go into an `extra` JSON column while sensitive fields such as card number and CVV are AES-256-GCM encrypted at the same level as passwords (`secret_fields_enc` column); list shows masked values (card number last-4 only) and copying goes through the auto-clear channel; the toolbar gains a kind filter and search covers kind fields and notes; the edit dialog renders fields dynamically per kind (allow-create dropdowns); legacy rows and old backups fall back to the "website" kind and the export format stays backward compatible.

### Changed

- Quick launcher: the main panel now collapses after a launcher item or quick action succeeds; it stays open on failure so the error is visible.
- Clipboard: after an entry is copied (text / image), the main panel collapses once the "Copied" toast closes (skipped if you switch tabs meanwhile).

### Fixed

- Fix pet avatar changes not taking effect after the first one: avatars now use unique file names (`avatar-<timestamp>.<ext>`) so same-name overwrites are no longer cached by the WebView / `asset` protocol; old avatar files (including legacy `avatar.<ext>`) are cleaned up automatically.
- The release CI size-gate step now invokes `python` on Windows runners (the `python3` alias is not guaranteed on the Windows image).
- Fixed duplicated `launch_group` calls in the hub release workflow: each group of files was uploaded twice (the success response of the first call was overwritten); after dedupe each group is sent exactly once.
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
