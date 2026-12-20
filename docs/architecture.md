# Architecture

How the scanner is put together and why. For the reasoning behind each choice, follow the ADR links. For rules, see [CLAUDE.md](../CLAUDE.md). For a guided tour of the Rust code, see [rust-primer.md](rust-primer.md).

> Status: design of record for v0.1 (echoes). Sections marked *(planned)* describe code that doesn't exist yet. Update this file in the same change that makes it true.
>
> Implemented so far: capture/OCR/input adapters (Windows, macOS), safety, Diagnostics, bundled game data, batched region reads, the **watch-mode echo session** (`src/session/`: `echoSession.ts` → `echoExtract.ts` → `exportScan.ts`), auto mode, and the app shell with Review & export and Help & feedback ([§11](#ui)).

## 1. The big picture

```mermaid
flowchart LR
  subgraph Game["Wuthering Waves (untouched)"]
    GW[Game window]
  end

  subgraph Rust["Rust core: thin OS adapters (src-tauri)"]
    WF[WindowFinder]
    FS[FrameSource<br/>WGC / ScreenCaptureKit]
    CR[crop + mask]
    OCR[OcrEngine<br/>Vision on macOS]
    IN[InputDriver<br/>SendInput / CGEventPost]
    SF[safety<br/>arm · clamp · abort]
  end

  subgraph TS["TypeScript brain (src)"]
    SS[ScanSession]
    CL[classifyScreen]
    EX[extractors]
    NAV[auto navigator]
    TESS[Tesseract reader<br/>tesseract.js workers, Windows]
    CORE["@wutheringtools/scanner-core<br/>parse · match · layouts"]
  end

  OUT[(WutheringToolsScan<br/>JSON)]
  WEB[Wuthering Tools web app<br/>/import/scan]

  GW -- pixels only --> FS
  WF --> FS --> CR --> OCR
  CR -- small crops + fingerprints --> SS
  OCR -- text + boxes --> SS
  CR -- full-size crops, Windows --> TESS -- text + boxes --> SS
  SS --> CL --> EX --> CORE
  SS --> NAV -- click / key requests --> SF --> IN -- OS input --> GW
  EX --> OUT -- file / clipboard --> WEB
```

**Rule of thumb:** Rust knows *how to talk to the OS*. TypeScript knows *what the game screen means*. ([ADR 0003](adr/0003-rust-adapters-ts-brain-split.md))

| Layer | Owns | Doesn't own |
|---|---|---|
| Rust `platform/` | Finding the window, grabbing frames, cropping, native OCR (macOS echoes, Diagnostics), sending input | Any knowledge of echoes, stats, screens |
| TS `ocr/` | Which engine reads echo text, and the Tesseract reader (prep, settings, worker pool) | What the text means |
| Rust `safety` | Whether input is allowed right now, clamping, abort, User ID masking | Deciding *what* to click |
| TS `session/` | Screen classification, extraction, confidence, dedupe, output | OS calls |
| TS `auto/` | What to click next and when the screen has settled | How a click is delivered |
| `scanner-core` (npm, shared with the web app) | Parsing, fuzzy matching, ROI fractions. Game data is supplied by Wavescan ([ADR 0019](adr/0019-consume-scanner-core-with-injected-data.md)) | Anything desktop-specific |

## 2. One frame, end to end (watch mode)

1. **`FrameSource`** delivers the game window's client area as BGRA (about 8–60 fps, depending on mode). The cursor isn't captured. Windows HDR frames are normalized from scRGB/RGBA16F to BGRA8 inside the WGC adapter before the shared pipeline sees them ([ADR 0039](adr/0039-windows-hdr-capture-normalization.md)).
2. **Fingerprint** (Rust): tiny luma grids of the panel and stats regions, which are cheap to compare. They're sent to TS with each frame tick.
3. **`ScanSession`** (TS) runs the existing `stability.ts` gate. It acts only on a *stable and novel* frame: the panel stopped changing and differs from the last one read.
4. **`classifyScreen`** (`src/session/classifyScreen.ts`) finds which screen this is (v0.1: `bag.echoes`, or `unknown`) from the bag header ("Echoes  2969/3000"), which is read with the echo's regions from the same pinned frame ([ADR 0031](adr/0031-classify-the-screen-from-the-bag-header.md)). An `unknown` frame is counted (`wrongScreen`) and not extracted. Auto mode runs a stricter check, header plus a panel that reads as an echo, **before arming**, so it never clicks on the wrong screen or into a menu.
5. The **extractor** for that screen reads the regions it needs (ROI fractions from `scanner-core` `layout.ts`) from that exact pinned frame, through `src/ocr/` ([ADR 0027](adr/0027-tesseract-reads-echo-text-on-windows.md)):
   - **macOS:** `read_regions`. Rust crops each region and OCRs it with Vision, then returns text + line boxes.
   - **Windows:** `crop_regions`. Rust returns the full-size crops (through `crop_outside_user_id`), and the Tesseract reader (`src/ocr/tesseract.ts`, started by the page) converts them to greyscale. It enlarges the substat label and value columns 2× with no extra contrast. All other crops use 3× enlargement and ×1.5 contrast. A pool of 3 tesseract.js workers reads the prepared crops. A name that doesn't match any echo (or came back empty) is read again in sparse-text mode. Text + line boxes come back in the same shape as `read_regions`. The set icon comes back as a small bitmap, sampled from the same frame as the fingerprints, and is matched against bundled reference icons ([ADR 0022](adr/0022-set-icon-matching-with-bundled-references.md)).
6. The extractor feeds that into `scanner-core` (`parseEchoCandidate`, `resolveEchoByNameAndCost`, substat snapping) and `src/session/setIcon.ts` (the echo's 2–3 possible sets only) → a candidate with per-field `high|low` confidence.
7. **Dedupe** by signature (`dedupe.ts`) → candidate store → the live UI list.
8. On export: candidates → `WutheringToolsScan` JSON (validated against `schema/scan.v1.json`).

The full frame never crosses IPC. Only fingerprints, the regions being read and text do ([ADR 0003](adr/0003-rust-adapters-ts-brain-split.md)).

## 3. Watch vs auto: same pipeline, different driver

```mermaid
stateDiagram-v2
  direction LR
  state "Watch mode" as W {
    [*] --> Waiting
    Waiting --> Reading: stable + novel frame
    Reading --> Waiting: candidate stored
  }
  state "Auto mode (bag.echoes)" as A {
    [*] --> Calibrate
    Calibrate --> SelectCell: layout OK, sorted by level
    SelectCell --> AwaitSettle: click cell (r,c)
    AwaitSettle --> Enqueue: 2 identical stats fingerprints
    Enqueue --> SelectCell: next cell
    Enqueue --> Scroll: end of visible rows
    Scroll --> SelectCell: rows moved
    Scroll --> Done: nothing moved (end of list)
    Enqueue --> Done: level < user minimum
  }
  A --> Aborted: user input · F8 · focus lost · click cap
```

- **Watch mode** sends no input at all. It needs no admin rights (Windows) and only Screen Recording permission (macOS).
- **Auto mode** is opt-in and armed per session. The navigator (`src/auto/navigator.ts`) clicks every card from the top of the list, reads it, and scrolls in steps small enough (under half a row) that it always knows which list row is on screen; when it can't follow the grid it stops with a reason instead of guessing. The target is ≤150 ms per echo; measurements are in [screens/echoes.md](screens/echoes.md). ([ADR 0006](adr/0006-watch-and-auto-modes-and-fair-play-risk.md))
  - Each echo's read (OCR) starts as soon as its panel settles and runs while the next card is clicked, at most two at a time, reported in list order. Rust keeps the last 4 sampled frames readable so the next click's sampling doesn't unpin the frame a read needs ([ADR 0025](adr/0025-keep-recent-frames-pinned-so-reads-overlap-clicks.md)).

## 4. Rust trait seams

Everything OS-specific sits behind four traits in `src-tauri/src/traits.rs`. Tests use the fakes in `src-tauri/src/testing.rs`, which simulate the window (focus, minimise, close), the cursor and user mouse movement, OS input rejection, and replayed frames. Platform implementations live in `platform/` (`platform::create()` picks one per OS). **Windows** is implemented: Win32 window enumeration, `windows-capture` (WGC, cursor off, border off on Windows 11, cropped to the client area so a windowed game's title bar and borders are dropped at any display scaling ([ADR 0026](adr/0026-crop-windows-captures-to-the-client-area.md)); each optional setting is requested only when the Windows build supports it, otherwise the system default is kept), and `Windows.Media.Ocr` (en-US; Diagnostics "Read text" only, since echoes are read by Tesseract, [ADR 0027](adr/0027-tesseract-reads-echo-text-on-windows.md)). **macOS** is implemented: `objc2-screen-capture-kit` (window list + single-window capture), Vision OCR, Core Graphics events, and Accessibility/Screen Recording checks with instructions ([ADR 0018](adr/0018-macos-adapters.md)). `platform/unsupported.rs` covers only Linux (the Docker check container).

Key types:

- `GameWindow { id, client_rect, scale_factor, focused, minimized }`, always re-queried before an action.
- `Frame`: BGRA pixels with no row padding, plus a sequence number. Windows HDR is normalized before a `Frame` is created; no downstream component handles RGBA16F.
- `CaptureColorMode`: SDR (default), manual HDR, or automatic Windows display detection. Non-Windows adapters remain SDR-only.
- `Key`: a **closed list** (`Escape`, `B`, `C`), so auto mode can never type anything else.
- Layout coordinates are fractions (`FracPoint`, `FracRect`) of the client area, converted to pixels only at the last moment (`geometry.rs`). Out-of-range fractions are **refused, never clamped**.

| Trait | Windows impl | macOS impl | Fake (tests) |
|---|---|---|---|
| `WindowFinder` | Win32 `EnumWindows`, window class `UnrealWindow` + title | SCK shareable-content snapshot, app name / title | Fixed rect |
| `FrameSource` | `windows-capture` (Windows.Graphics.Capture) | `objc2-screen-capture-kit` (SCStream, single-window filter) | PNGs/video frames from `fixtures/` |
| `OcrEngine` | `Windows.Media.Ocr` via `windows` crate (Diagnostics only) | Vision `VNRecognizeTextRequest` via `objc2-vision` | Canned text per crop |
| `InputDriver` | `SetCursorPos` + `SendInput` (scancodes) | `CGEvent` posts + Accessibility check | Records calls for assertions |

([ADR 0004](adr/0004-native-os-ocr-with-tesseract-fallback.md), [ADR 0005](adr/0005-window-capture-wgc-and-screencapturekit.md), [ADR 0027](adr/0027-tesseract-reads-echo-text-on-windows.md))

## 5. IPC commands

Implemented (milestone 3). Each one is listed in `build.rs` and granted in `capabilities/default.json` ([ADR 0016](adr/0016-diagnostics-screen-and-capture-commands.md)):

| Command | Args → Result | Notes |
|---|---|---|
| `app_info` | `()` → `AppInfo { name, version, platform }` | |
| `find_game_window` | `()` → `GameWindow` | Matches window class `UnrealWindow` + title; never opens the game process |
| `window_candidates` | `()` → `WindowCandidate[]` | Only titles containing "Wuthering" |
| `start_capture` / `stop_capture` | `{ maxFps, colorMode?, hdrWhiteNits? }` → `GameWindow` / `()` | fps clamped 1–60; omitted color options keep SDR; Auto uses Windows reference white unless an explicit value is supplied |
| `capture_status` | `()` → `CaptureStatus { running, color_mode, hdr_white_nits, fps, frame }` | Actual mode and reference white are null while stopped; see [ADR 0039](adr/0039-windows-hdr-capture-normalization.md) |
| `capture_preview` | `{ maxWidth }` → raw bytes `[w u32][h u32][RGBA]` | Downscaled, **User ID masked in Rust** |
| `ocr_region` | `{ region: FracRect }` → `OcrResult { lines, elapsed_ms, width, height }` | Crops via `crop_outside_user_id`; runs on a blocking worker thread |
| `auto_mode_status` | `()` → `AutoModeStatus { state, actions_used, stop_key_active }` | `state`: `"Disarmed"` · `"Armed"` · `{ "Aborted": reason }`. `stop_key_active`: F8 is claimed |
| `arm_auto_mode` / `disarm_auto_mode` | `{ confirmation }` / `()` → `AutoModeStatus` | Arming needs the exact phrase; never persisted. Arming claims F8 as the stop key, disarming (or any abort) gives it back ([ADR 0024](adr/0024-f8-stop-key-and-auto-scroll.md)) |
| `auto_focus_game` | `()` → `AutoModeStatus` | Guarded; needs arming, not focus ([ADR 0017](adr/0017-input-spike-and-auto-mode-commands.md)) |
| `auto_click` | `{ target: FracPoint }` → `AutoModeStatus` | Every `AutoMode` check; Windows: `SetCursorPos` + `SendInput` |
| `auto_scroll` | `{ target: FracPoint, ticks }` → `AutoModeStatus` | Same checks as a click, plus at most 40 notches either way (`MAX_SCROLL_TICKS`); negative scrolls down ([ADR 0024](adr/0024-f8-stop-key-and-auto-scroll.md)) |

| `sample_regions` | `{ regions: FracRect[], maxWidth }` → raw bytes `[seq u64][count u32]` + per region `[w u32][h u32][RGBA]` | Small images for change detection (fingerprints computed in TS by scanner-core). **Pins** the sampled frame (the last 4 distinct frames stay pinned, [ADR 0025](adr/0025-keep-recent-frames-pinned-so-reads-overlap-clicks.md)) |
| `read_regions` | `{ seq, regions: RegionRead[] }` → `RegionText[]` | OCRs the **pinned** frame `seq` (so text matches the frame judged stable), one thread per region; `FrameExpired` if `seq` isn't one of the pinned frames |
| `crop_regions` | `{ seq, regions: FracRect[] }` → raw bytes `[count u32]` + per region `[w u32][h u32][RGBA]` | Full-size crops of the **pinned** frame `seq` for the Tesseract reader (Windows), through `crop_outside_user_id`; held in memory only ([ADR 0027](adr/0027-tesseract-reads-echo-text-on-windows.md)) |

*(Planned)*: `layout_check`, scroll/key commands (driver already supports them), F8 stop hotkey, `save_debug_frame` (setting-gated, masked).

Errors cross IPC as `{ kind, message }` (`error.rs` → `src/ipc/types.ts`). `src/ipc/commands.ts` has one typed wrapper per command, plus `errorMessage` / `errorKind`.

## 6. Threads

- **Capture thread** (owned by the capture crate) → latest frame kept in a single-slot buffer. Old frames are dropped, never queued.
- **OCR threads** (Rust, one per region) run the native OCR calls in parallel.
- **Tesseract reader** (Windows): the page prepares the crops (about 12 ms per echo) and hands them to a pool of 3 tesseract.js workers, so the slow part (reading) never blocks the UI. The page starts those workers itself: started from inside another web worker, they never loaded on Windows (WebView2). It starts on the first read (about a second) and gives up with an error if Tesseract hasn't started after 30 s.
- **Tauri main thread** handles IPC only and never blocks on capture or OCR.
- **Webview (TS)**: session logic. The TS queue keeps clicking (auto) separate from reading.

## 7. Security model {#security}

| Control | Where |
|---|---|
| Window-only capture | `FrameSource` takes a window id. There's no desktop-capture code path |
| No memory/file access to the game | Nothing in the codebase opens the game process or install dir. Reviewed in PRs per CLAUDE.md |
| Input gating | `safety::AutoMode`: armed (typed phrase) → window exists, focused, not minimised → cursor where we left it (else the user took over) → target inside the client rect → under the action cap. **Any failure aborts** until the user re-arms |
| Abort | Cursor-drift check between our clicks, F8 global hotkey, focus-loss event |
| User ID never read | `crop_outside_user_id` refuses OCR crops (and the Tesseract reader's crops) that overlap it. `mask_user_id` blacks it out before anything is written to disk ([ADR 0013](adr/0013-user-id-masking.md)) |
| Tauri capabilities | `src-tauri/capabilities/default.json`: our commands, `core:default`, three window permissions for the mini window, and `opener:allow-open-url` scoped to our GitHub repository, the Fair Play Policy page and Wuthering Tools' Settings page ([ADR 0028](adr/0028-browser-links-mini-window-and-saved-scan.md)), and `updater:allow-check` / `allow-download` / `allow-install` + `process:allow-restart` for app updates ([ADR 0035](adr/0035-in-app-updates.md)) |
| CSP | `default-src 'self'`. No remote scripts or styles. `script-src 'self' 'wasm-unsafe-eval'` lets the bundled Tesseract compile its WebAssembly (not JavaScript `eval`); `worker-src 'self'` and `connect-src 'self'` let its workers start and load the bundled core and model ([ADR 0027](adr/0027-tesseract-reads-echo-text-on-windows.md)). `connect-src` also allows `https://www.wutheringtools.com`, for the game-data download only ([ADR 0034](adr/0034-download-signed-game-data-on-launch.md)) |
| Least privilege | Admin (Windows, the user runs Wavescan as administrator: [ADR 0023](adr/0023-auto-mode-requires-administrator-on-windows.md)) / Accessibility (macOS) needed only for auto mode |
| Supply chain | `cargo deny`, `npm audit`, lockfiles committed, signed + attested release builds ([ADR 0011](adr/0011-signing-provenance-and-updater.md)) |

### Network {#network}

Only these outbound connections exist ([ADR 0010](adr/0010-no-telemetry-network-allowlist.md)):

| Host | Purpose | Verified how |
|---|---|---|
| `github.com` + GitHub's download host (`release-assets.githubusercontent.com` / `objects.githubusercontent.com`) | Once per launch, the channel's `latest.json` (releases or tester builds); the installer (~6 MB) when it names a newer version. Made by Rust (`tauri-plugin-updater`), so outside the CSP; no off switch; counted in "What Wavescan did this session". Local builds never check | minisign signature on the installer, checked in Rust against `plugins.updater.pubkey` in `tauri.conf.json`. A bad signature is refused and nothing installs ([ADR 0035](adr/0035-in-app-updates.md)) |
| `www.wutheringtools.com` | `scanner-data.json` on every launch, and `scanner-assets.json` (pictures) when it names new ones. No off switch; counted in "What Wavescan did this session" | ECDSA P-256 signature (inside the file) checked with WebCrypto against `src/data/trusted-keys.json`, plus both hashes. Anything else is ignored and the saved or bundled copy stays in use ([ADR 0034](adr/0034-download-signed-game-data-on-launch.md)) |

Adding a host means: ADR → this table → the README table → CSP `connect-src` (for the webview; Rust plugins like the updater only reach their configured endpoint).

**Pages opened in the browser aren't Wavescan connections.** Help & feedback, Report a problem, the auto-mode risk step, Review's "Copy and open Wuthering Tools" / "Copy and open Tacet Lab" and the sidebar's Discord link can ask the OS to open a page in the user's default browser, limited by the opener scope to `https://github.com/wavescan/wavescan/*`, Kuro's Fair Play Policy page, `https://www.wutheringtools.com/settings`, `https://dj12421.github.io/Tacet-Lab/?import=1` and the Discord invite `https://discord.gg/2dP2SnsZXM` ([ADR 0028](adr/0028-browser-links-mini-window-and-saved-scan.md), [ADR 0037](adr/0037-other-sites-can-import-the-scan.md), [ADR 0038](adr/0038-discord-link-in-the-sidebar.md)). The browser makes that request; Wavescan sends nothing, and a bug report is only posted when the user presses Submit on GitHub.

The Tesseract reader makes no connections: its worker script, WebAssembly core and model (`public/tesseract/`, served from the app at `/tesseract/` by the Vite config) all load from the app itself, and tesseract.js's default CDN is never used.

## 8. Game data freshness

Game data (echo names, sets, costs, stat tables, characters, weapons) comes from Wuthering Tools, which publishes it as `https://www.wutheringtools.com/scanner-data.json` on every deploy ([ADR 0020](adr/0020-game-data-snapshot-and-source.md)).

- **Bundled snapshot:** `src/data/scanner-data.json`, plus `src/data/scanner-assets.json` (WT's 32×32 set-icon references for set matching, [ADR 0022](adr/0022-set-icon-matching-with-bundled-references.md), and 80×80 echo pictures, [ADR 0029](adr/0029-bundled-echo-pictures.md)). Both are committed; refresh them with `npm run data:update`, which checks the format, version, hashes and signature. `scannerData.ts` / `scannerAssets.ts` validate them, and `main.ts` loads them before anything else runs.
- **Download on every launch** ([ADR 0034](adr/0034-download-signed-game-data-on-launch.md)): `gameData.ts` starts with the bundled copy, or the copy saved by an earlier launch when that's newer. Then it downloads `scanner-data.json` in the background, and `scanner-assets.json` too when it names a different pictures hash. `gameDataDownload.ts` checks everything: format, version, both hashes, and the signature (`signature.ts`, WebCrypto, keys in `trusted-keys.json`). A download that passes is saved to localStorage (`savedGameData.ts`) and applied once no scan is running (`whenNotScanning`). Anything that fails keeps the data in use, and the reason is shown. A newer data format shows "update Wavescan" on the home screen.
- **What the user sees:** Help → About this copy shows the echo count, hash and status (up to date, saved or built in, and why). Bug reports and Diagnostics include the hash, source, publish date and the last problem (`describeGameData`).
- **Automated sync:** `game-data-sync.yml` runs `data:update` daily (or on demand) and opens a PR when Wuthering Tools published different data or pictures, listing the changed entries for review. It keeps the offline fallback current. Tester builds run `npm run data:check` and flag stale data in their notes ([ADR 0033](adr/0033-automated-game-data-sync.md)).

## 9. Output & handoff

- Contract: [`schema/scan.v1.json`](../schema/scan.v1.json) ([ADR 0008](adr/0008-scan-json-schema-v1.md)). It uses the web app's PascalCase keys, so the web app does no fuzzy matching.
- Handoff: **Save file** or **Open in Wuthering Tools** (JSON → clipboard, then the OS opens `/import/scan`, where the user clicks Paste). No URL payload, no localhost server, no upload ([ADR 0009](adr/0009-handoff-via-file-and-clipboard-no-server.md)).

## 10. Build & release

- CI (`.github/workflows/ci.yml`): fmt, clippy, nextest, deny, vitest, vue-tsc, and the fixture replay (Tesseract on both, Vision on macOS) on `windows-latest` + `macos-15`.
- `retry-mac-jobs.yml`: when a CI, tester build or release run fails only because a job never got a runner (GitHub's Apple Silicon Macs are sometimes all busy, and a job waiting about 15 minutes is cancelled), it re-runs the failed jobs, up to twice. A job that ran and failed is never retried.
- Shared build (`build-app.yml`, called by the two below): sets the version (`scripts/set-version.mjs`), builds NSIS `.exe` (Windows) and `.app` + `.dmg` (macOS, ad-hoc signed), and with the updater key signs the update files (`tauri.updates.conf.json`; tester builds add `tauri.tester.conf.json` for their channel). The commit id is compiled in as `WAVESCAN_BUILD`.
- Tester builds (`tester-build.yml`, on merge to `main`): version `<patch after the latest release>-tester.<run number>` → rolling `tester-build` pre-release with `latest.json` (`scripts/updater-manifest.mjs`) and SHA-256 sums. Installed tester builds update to it. A warning is added when the bundled game data is older than wutheringtools.com.
- Game-data sync (`game-data-sync.yml`, daily): opens a PR updating `src/data/` when Wuthering Tools' data changed, then starts CI on it ([ADR 0033](adr/0033-automated-game-data-sync.md)).
- Release (`release.yml`, Actions → Release with a version, on main): checks the version is new → shared build, update signing required → tag `vX.Y.Z`, GitHub Release marked latest with `latest.json`, fixed-name installers, SHA-256 sums and `actions/attest-build-provenance` attestations. Every installed release copy updates to it ([ADR 0035](adr/0035-in-app-updates.md)). OS code signing (Azure Trusted Signing, Developer ID + notarization, [ADR 0011](adr/0011-signing-provenance-and-updater.md)) is still to do.
- In the app (`src/update/`): one check per launch; a newer version downloads in the background and shows "Restart to update" (`UpdateBanner.vue`); if it's still not installed at the next launch, it installs then (`UpdateLaunchScreen.vue`, "Not now" for that session); a `minimumVersion` above this version installs at once. Never during a scan (`navigation.busy`).

## 11. Screens and UI state {#ui}

`App.vue` is a sidebar (`components/AppNav.vue`) plus one screen at a time, chosen by the small reactive `ui/navigation.ts` (no router: there are no URLs). While a scan runs, `navigation.busy` keeps the user on Scan, which stays mounted so the session keeps going.

| Screen | File | What it does |
|---|---|---|
| Home | `views/HomeView.vue` | Game setup checklist (`setup/readiness.ts`: window found, not minimised, 16:9/16:10, administrator on Windows; language and HDR are reminders because they can't be detected yet), watch vs auto, a saved scan to continue |
| Scan | `views/ScanView.vue`, `views/AutoModePanel.vue` | Watch mode live view (just-read echo, pace, pause, mini window) and auto mode as four steps (risk → permissions → prepare the game → typed confirmation) |
| Review & export | `views/ReviewView.vue`, `components/EchoCard.vue`, `components/FieldFixer.vue` | Every echo, filters, a "check them now" walk through flagged fields, fixes limited to values the game allows, copy the scan |
| Diagnostics | `views/DiagnosticsView.vue` | Unchanged ([ADR 0016](adr/0016-diagnostics-screen-and-capture-commands.md)) |
| Settings | `views/SettingsView.vue` | Colour scheme (`components/ThemePicker.vue`, `settings/theme.ts`), in-game name (`components/PlayerNameField.vue`) and optional Windows HDR capture (`components/CaptureColorSettings.vue`, `settings/captureColor.ts`). Choices stay on this PC. `settings/captureStart.ts` gates Watch, Auto and Diagnostics on HDR confirmation ([ADR 0039](adr/0039-windows-hdr-capture-normalization.md)) |
| Help & feedback | `views/HelpView.vue`, `views/ReportView.vue` | Offline troubleshooting (`help/troubleshooting.ts`), what the app did this session (`feedback/activity.ts`, counted in `ipc/commands.ts`), source at the build's commit, and Report a problem (`feedback/issue.ts`) |

**The scan store** (`review/scanStore.ts`) holds the echoes from both modes, oldest first, plus each echo as first read so fixes can be undone. Fixes are pure functions in `review/fields.ts` that return a new candidate: they raise the field's confidence and add it to `checked`, which `exportScan.ts` honours. `flaggedFields` lists exactly what the export would put in `lowConfidence` (a test keeps the two in step).

**Saved scan.** The store keeps a copy in the webview's `localStorage` (`wavescan.scan.v1`) so a scan survives closing the app before exporting: echo data and the raw text of the echo panel only, never pictures or the User ID ([ADR 0028](adr/0028-browser-links-mini-window-and-saved-scan.md)).

**Equipped by.** Each echo keeps the "Equipped by" line's raw text (`raw.equippedBy`). `session/equippedBy.ts` works out who it is whenever it's needed, with scanner-core's `matchEquippedBy`, the game data's characters and the player's in-game name (`settings/playerName.ts`, `localStorage` key `wavescan.playerName`, set on the Scan screen or in Settings). The main character exports as `"Rover"`; an unclear name exports `null`, flagged. Diagnostics and bug reports pass all text through `redactPlayerName`, so the in-game name never leaves the PC ([ADR 0030](adr/0030-equipped-by-and-the-in-game-name.md)). The game can draw the line a moment after the stats, too late for the read and too small for the panel fingerprint to notice. So after a read with no line, watch mode keeps sampling just that box for 1.5 s (`session/equippedByWatch.ts`). If a line appears and holds while the panel stays on the same echo, it OCRs that box and reports the echo again (`onCandidateUpdate` → `scanStore.addLateEquippedBy`), flagged `equippedByLate` until the user checks it. Auto mode doesn't do this yet.

**Problems** from Rust (`{ kind, message }`) and auto-scan endings go through `feedback/problems.ts`, which gives each one a plain cause, fix steps and whether to offer "Report this".

**Theme.** `style.css` defines six DaisyUI themes, three colour schemes taken from Wuthering Waves (Echo Glass, Solaris Gold, Jade & Blossom) in dark and light, each with a bundled title font ([ADR 0036](adr/0036-colour-schemes-and-bundled-title-fonts.md)). The person picks one under Settings → Appearance (`views/SettingsView.vue`, which also holds the in-game name); `settings/theme.ts` keeps it in `localStorage` (`wavescan.theme`, default Echo Glass dark) and sets `data-theme` before the app mounts. In every theme `primary` is the main action, `accent` is gold (names, levels), amber means "please check" and `secondary` "checked by you"; every status also has a text label. The shapes (sharp corners, 24° slants, gaps instead of outlines) follow the mark ([docs/brand](brand/README.md)).
