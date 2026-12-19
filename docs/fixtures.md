# Fixtures

Real game captures are the ground truth for this project. ROIs are measured from them, and extractors are tested against them.

## Layout

```
fixtures/
  screens/<screen>/<WxH>/<name>.png    full-size capture, User ID masked, one folder per resolution
  screens/<screen>/<WxH>/<name>.json   golden: what the image really shows (same basename)
  screens/echoes-grid/<WxH>/<name>.png  grid frames for auto mode (masked), goldens in screens/echoes-grid/grid.json
  screens/unknown/<WxH>/<name>.png      other screens a scan must skip (masked); <name>.json says what it shows and how it must classify
  raw/                                 ignored by git: originals, videos, unmasked captures
```

`<screen>` matches the classifier id in kebab form: `echoes`, later `resonator-list`, `character-forte`, and so on.

## Adding a fixture

1. Put the original capture in `fixtures/raw/` (convert JPEG to PNG first).
2. Mask it into place:

   ```bash
   npm run fixtures:mask -- "fixtures/raw/<original>.png" fixtures/screens/echoes/2880x1800/<name>.png
   ```

   This is `src-tauri/examples/fixtures.rs`, which calls the app's own `safety::mask_user_id` ([ADR 0013](adr/0013-user-id-masking.md)). It needs Rust, so on a Mac without it run it in the Docker shell (`docker compose run --rm shell`). The output is an RGB PNG with no metadata. Xbox Game Bar screenshots carry `Microsoft.GameDVR.*` text (including an author field), and this drops it.
3. Write `<name>.json` by reading the image (see [Goldens](#goldens)).
4. Run `npm run test:fixtures:tesseract` (any OS, or `npm run check`), or `npm run test:fixtures` on macOS for Vision too, or push and let CI run it.

## Goldens

One JSON per echo screenshot, using the scan file's keys ([`schema/scan.v1.json`](../schema/scan.v1.json)):

```json
{
  "echo": "SabercatProwler",
  "echoSet": null,
  "cost": 3,
  "rank": 5,
  "level": 25,
  "stat": "Fusion",
  "substats": [{ "type": "CritDMG", "value": 17.4 }, { "type": "ATK_FLAT", "value": 40 }],
  "equippedBy": null,
  "notes": "What's special about this capture"
}
```

- `echoSet: null` means **not confirmed yet**, so it isn't compared. The game shows the set only as an icon: compare it with the reference icons (the `icon` URLs in `src/data/scanner-data.json` → `echoSets`) or check in game.
- `equippedBy` is the character key, `"Rover"` when the line shows the player's in-game name (the fixtures' account is "Clover": `FIXTURE_PLAYER_NAME` in `tests/support/echoReplay.ts`), or `null` when the panel has no "Equipped by" line. An unflagged wrong `equippedBy` counts as **wrong** even when it's `null`, since `null` means "not equipped".
- Rarity: gold name = 5, purple = 4, blue = 3, green = 2.

## Windows HDR comparison

The three `1920x1080/leviathan-plus25-*` captures show the same equipped echo in native SDR, Automatic HDR at 280 nits and manual HDR at 350 nits. These are full game-window frames after capture normalization. Replay exercises text recognition on those pixels. It cannot test Windows display detection or the HDR conversion itself.

The 280-nit frame reproduced two flagged substat misreads with the previous preprocessing. The Tesseract replay requires all three fixtures and checks all five substats on each frame. The pink scissors match the Thread of Severed Fate reference icon on all three frames. Each golden checks the set as well as the text.

## Fixture replay (`npm run test:fixtures`)

Every screenshot that has a golden goes through the app's real pipeline, once per engine that reads echoes:

| Replay | Engine (where the app uses it) | Pipeline | Runs on |
|---|---|---|---|
| `tests/tesseractReplay.fixtures.ts` | Tesseract (Windows, [ADR 0027](adr/0027-tesseract-reads-echo-text-on-windows.md)) | `echoReadRegions` → full-size crops → `src/ocr/tesseract.ts` (the app's prep, settings and pool, with the bundled model) → `extractEcho` → `toScanEcho` → compare | Any OS, no Rust needed: `npm run test:fixtures:tesseract`. Part of `npm run check` |
| `tests/fixtureReplay.fixtures.ts` | Vision (macOS) | `echoReadRegions` → `regions::read` + Vision (Rust tool) → `extractEcho` → `toScanEcho` → compare | macOS only |

The set icon and main-stat label samples come from the Rust tool in the Vision replay, and from `tests/support/pngSample.ts` (the same crop-and-average) in the Tesseract one.

Each field gets one outcome (`tests/support/fixtureCompare.ts`):

| Outcome | Meaning | Fails the test? |
|---|---|---|
| correct | matches the golden | no |
| flagged | wrong or missing, but in `lowConfidence`, so the web app asks the user | no |
| missing | exported as `null` ("couldn't read it", ADR 0008) | no |
| wrong | a different value, or a dropped or extra substat, not flagged: a **silent misread** | **yes** |
| skipped | golden not confirmed (`echoSet: null`), or a field the scanner doesn't read yet (none right now) | no |

Substats are matched by type and value, not position, so one dropped row doesn't make the rows after it look wrong. The run ends with an accuracy line (`correct / compared`). The release gate is **≥ 99%** (CLAUDE.md). When a fixture has problems, the test prints the raw OCR text of every region, which is usually enough to see what went wrong.

Every echo fixture is on Bag → Echoes, so each one must also classify as `bag.echoes` and pass the auto-mode screen check (`src/session/classifyScreen.ts`, [ADR 0031](adr/0031-classify-the-screen-from-the-bag-header.md)). A wrong `unknown` fails the test, because it would silently drop the echo. Captures of other screens are in `screens/unknown/`: each must classify as `unknown` and fail the auto-mode check with `wrong-screen`, so watch mode skips it and auto mode never arms on it. So far: Bag → Weapons, Data Bank → Echo Gallery (its header says "Echo Gallery", two edits from "Echoes"), a character's echo screen, which shows a full echo panel but no bag header, and Bag → Echoes behind an item popup (added 2026-10-12, windowed 1920×1080, rebuilt like the echo captures). The game blurs everything behind a popup, so the header doesn't read and it's `wrong-screen` too. Nothing captured yet reaches `no-echo` (header readable, panel not); it stays as a backstop for an overlay that doesn't blur.

`tests/gridReplay.fixtures.ts` does the same for the grid (auto mode): it samples `GRID_STRIP` through the Rust tool and checks the fully visible rows and scroll shifts in `screens/echoes-grid/grid.json`. It needs no OCR, so it also runs in the Docker container (`npx vitest run --config vitest.fixtures.config.ts tests/gridReplay.fixtures.ts` in `docker compose run --rm shell`).

`npm run test:fixtures` runs every replay this OS supports. CI runs it on the Windows and macOS runners after `cargo nextest`, so every change is checked against both engines. It isn't part of `npm test` because it takes a minute or so. Both replays refuse a screenshot whose User ID area isn't masked, so an unmasked capture fails `npm run check` and CI.

Change a Tesseract setting (`src/ocr/tesseract.ts`) only with a replay run before and after. Measured 2026-10-08: 100% of 272 fields on the 27 fixtures, about 150 ms per crop on an M-series Mac. Measured 2026-11-11, after the substat value column was limited to digits, `.` and `%` (issues #88, #89: a flat "40" read as "AO"): 100% of 340 fields on the 29 fixtures, about 115 ms per crop. Measured 2026-11-25, after a name that doesn't match an echo is read again in sparse-text mode (issue #102: Soulfrayer read as "SO"): 100% of 362 fields on the 31 fixtures, about 124 ms per crop.

Measured 2026-12-18 (PR #121) after switching both substat columns to 2× enlargement with no added contrast. Windows CI scored 395/395 fields across 36 echo fixtures at about 152 ms per crop. With the three Leviathan set icons confirmed, a local Linux replay of the same fixtures scored 398/398 at about 159 ms per crop. Both runs used three workers on different machines.

## Rules

1. **Mask the User ID before committing** (`npm run fixtures:mask`, above). `.gitignore` only lets PNG and JSON into `fixtures/screens/`, and the replay refuses unmasked images.
2. **No videos in git.** `.mp4`/`.mov` files are git-ignored. Keep them in `fixtures/raw/` locally, or attach them to a GitHub Release named `fixtures-YYYY-MM-DD` and record the link in the relevant `docs/screens/*.md`.
3. **Golden JSON is hand-checked** against the image. Never bulk re-record goldens to make a test pass.
4. Name files by what they show, e.g. `viridblaze-saurian-plus15.png`, not by timestamp.
5. Every bug report with a misread gets its (masked) frame added here, with a golden.
6. Size: full-size PNGs are about 3.5 MB each and stay in git history forever, so add a capture only when it shows something the existing ones don't.

## Coverage

| Screen | Have | Still needed |
|---|---|---|
| Bag → Echoes grid | 16:10: 4 frames of a manual scroll at 2304×1440 (two before/after pairs), plus the echo fixtures' grids. 16:9: 3 frames at 1920×1080 (a stacked echo selected, a half-cut last row, the end of the list with a last row of 2 cards), plus the 1920×1080 echo fixtures' grids (one-row scroll pairs) | 16:9 at 2560×1440 / 3840×2160 · a scroll by the scanner itself |
| Bag → Echoes | 16:10, Windows: 11 at 2880×1800 (5★ +15/+20/+25, one 4★, cost 1/3/4, wrapped labels, collab and "Reminiscence" names, an equipped echo, a toast over the grid), 1 at 2800×1752 (from a JPEG), two 2★ +0 (one with an HP main stat), a 2★ +5 whose unlocked slot isn't tuned (no substats). 16:9, Windows: 3 at 2560×1440 (a flat "DEF 40" / "ATK 40" on the last row, issues #88 and #89; Soulfrayer, whose model sits behind its name, issue #102), 15 at 1920×1080 (the same Soulfrayer, issue #102; +5/+15/+20/+25, cost 1/3/4, wrapped labels, flat HP, equipped echoes, a "Nightmare:" name whose "Equipped by" line watch mode once read too early), rebuilt from windowed desktop screenshots (see [`docs/screens/echoes.md`](screens/echoes.md)). Three full-size 1920×1080 Windows game-window captures of Leviathan (SDR, HDR 280 and 350 nits). Not in the repo yet: 2304×1440 | 16:9 at 3840×2160 and fullscreen · macOS · 3★ echoes · +10 echoes |
| Characters (v0.2) | none | see the roadmap checklist |
| Weapons (v0.3) | none | see the roadmap checklist |
