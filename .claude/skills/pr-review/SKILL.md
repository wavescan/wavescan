---
name: pr-review
description: Review a pull request or the local branch against Wavescan's rules: user safety (capture, User ID, synthetic input, network), accuracy, Rust and TypeScript standards, dependency and Dependabot changes, Tauri capabilities, the scan schema and IPC contracts, fixtures, docs and ADRs, and test coverage. Reports only Blockers, Should fix items and Nitpicks, in plain English, as one body comment (never inline comments). Use whenever the user asks to review a PR, review their branch or changes before opening a PR, or check someone else's PR (including Dependabot's).
---

# PR review

Produces **one plain-English review body**, grouped by severity, containing **only Blockers, Should fix items and Nitpicks**. No praise, no "looks good", no informational notes, no summaries of what the PR does, no inline comments.

The maintainer is a TypeScript developer who doesn't write Rust (CLAUDE.md). Explain Rust findings in terms they can act on: what breaks, and what the code should do instead.

## 0. Pick the target

| Invocation | Target | Base |
|------------|--------|------|
| no args | current branch, including uncommitted changes | `main` (merge-base) |
| `<PR number>` or PR URL | that GitHub PR | the PR's base branch |
| `<branch>` | that branch | `main` (merge-base) |

Optional flag: `--post`: post the finished review to the PR without asking first (PR targets only).

Get the diff:

```bash
# Local / branch
git fetch origin main
BASE=$(git merge-base origin/main HEAD)        # or <branch> instead of HEAD
git diff --stat $BASE                          # add HEAD/<branch> when not reviewing the working tree
git diff $BASE
git log --format='%h %s' $BASE..HEAD

# PR
gh pr view <N> --json title,body,baseRefName,headRefName,author,files,commits,statusCheckRollup
gh pr diff <N>
# fallback without gh:
git fetch origin pull/<N>/head:refs/review/pr-<N> && git diff $(git merge-base origin/main refs/review/pr-<N>) refs/review/pr-<N>
```

Never check out someone else's PR branch over the user's working tree: diff it by ref, or use a throwaway `git worktree` in the scratchpad (remove it afterwards). Never run scripts, `npm ci`, `cargo build` (build scripts run code) or install hooks from an untrusted external PR; only read the diff unless the user says it's safe to run. Dependabot PRs from this repo are fine to build and test.

Read the full current version of every changed file that isn't trivially small. A diff hunk alone hides the surrounding context (a caller that skips `AutoMode`, a test that no longer asserts anything, a `pub` item whose doc comment is now wrong).

If the PR has failing checks, read the failing job's log (`gh run view <run> --log-failed`) and find the real cause before reviewing anything else. A failure caused by `main` rather than the PR is not a finding against the PR, but say so in the delivery message (not in the body).

## 1. Review checklist

Work through every section. Each finding must point at a specific file (and line when it helps) and say concretely what's wrong and what to do instead. If you can't say what breaks, it's not a Blocker.

### User safety and trust (CLAUDE.md "Hard rules", priority 1)

These are hard constraints. Any breach without a new ADR is a Blocker.

- **Game process:** anything that reads or writes game memory, injects into the game, reads or modifies game install files, or captures network traffic.
- **Capture:** anything that captures more than the game window (full desktop, other windows, a display-wide capture used "just to find the window").
- **User ID:** OCR crops that don't go through `safety::crop_outside_user_id`; debug frames or bug-report exports that don't pass through `safety::mask_user_id`; the User ID region logged, persisted, OCR'd or put in a report ([ADR 0013](../../../docs/adr/0013-user-id-masking.md)). A layout or ROI change that moves the mask region needs fixtures at every resolution.
- **Frames on disk:** frames written anywhere except behind the user-enabled "Save debug frames" setting.
- **Network:** a new outbound host, `fetch`, Rust HTTP client or updater endpoint without an ADR **and** updates to the README "internet connections" table, `docs/architecture.md#network` and the CSP `connect-src` in `src-tauri/tauri.conf.json`. Any telemetry, analytics or crash reporting is a Blocker regardless.
- **Diagnostics and settings:** images or the in-game name added to diagnostics reports (ADR 0016), or settings from `src/settings/` exported or reported (ADR 0030).

### Synthetic input (auto mode)

- `SendInput`, `CGEventPost` or any other input API outside `src-tauri/src/platform/*/input.rs`, or not behind the `InputDriver` trait.
- An input call that doesn't go through `safety::AutoMode` (`click` / `scroll` / `press`), or a change that weakens its checks: armed, game window focused, point inside the client rect, click cap.
- Abort paths (physical user input, focus loss, the F8 hotkey) changed or added without tests. A navigator or input change with no abort or click-clamp test is a Blocker.
- Randomised timing, "humanisation", jitter, or anything that hides automation from anti-cheat. Waits must exist for correctness (frame settled), not stealth. Fixed sleeps where a frame-change wait would do are Should fix (priority 3, speed).
- Changes to what auto mode is allowed to do (new key, new screen, new kind of action) need an ADR and the README auto-mode section updated.

### Accuracy (priority 2)

- A low-confidence or ambiguous field guessed instead of flagged. A wrong substat silently imported is worse than a slow scan.
- Parsing, fuzzy matching or ROI logic forked into Wavescan instead of fixed in `@wutheringtools/scanner-core` (ADR 0019). Game data hand-edited in `src/data/scanner-data.json` or `scanner-assets.json` instead of refreshed with `npm run data:update`.
- `@wutheringtools/scanner-core` not pinned to an exact version in `package.json`.
- Extractor or navigator changes without a Vitest test against fixtures (`tests/*.spec.ts`, `tests/*.fixtures.ts`).
- Golden JSON in `fixtures/` changed in bulk or without the image to back it. Goldens are reviewed by eye, never re-recorded blindly: spot-check changed values against the PNG.
- A new fixture PNG that isn't masked (it must go through `npm run fixtures:mask`). Look at the bottom-right of each added image with the Read tool.
- ROI or layout change without fixtures at **every** resolution and an update to `docs/screens/<screen>.md`.

### Rust rules (`src-tauri/`)

- `unwrap()`, `expect()`, `panic!`, `todo!`, `unreachable!` or indexing that can panic outside `#[cfg(test)]`. Errors must be `Result<T, Error>` with a per-module `thiserror` enum that serializes as `{ kind, message }`.
- `unsafe` outside `src-tauri/src/platform/`, an `unsafe` block without a `// SAFETY:` comment that explains why it's sound, or one not wrapped in a safe function that has a test.
- A `pub` item without a `///` doc comment in plain English (what it does, why it exists, when it errors).
- Logic (geometry, timing, state, parsing) added to a platform file instead of an OS-independent module tested with the fakes in `src/testing.rs`.
- Clever code: macros of our own, needless generics or lifetimes, `async` the API doesn't force.
- Lints allowed broadly instead of locally with `#[allow(clippy::x, reason = "...")]`.
- macOS adapter changes without the matching update to `scripts/macos-probe/` (its deps must stay in sync, ADR 0018).
- OS-specific tests missing `#[cfg(target_os = ...)]`.

### TypeScript and Vue rules (`src/`)

- `any` without a comment, `@ts-ignore` / `@ts-nocheck` without a reason.
- Classes for domain logic (use plain modules and factory functions).
- Options API in new components (use `<script setup>`).
- `v-html`, `innerHTML`, `eval`, `new Function`, string `setTimeout`, or a URL built from OCR text, scan data or downloaded game data. OCR output and downloaded data are untrusted.
- Tesseract workers started from inside another worker (they must start from the page, `src/ocr/tesseract.ts`), or Tesseract settings spread outside `tesseract.ts`.
- Hard-coded colours instead of theme tokens; UI that ignores the brand rules in `docs/brand/` (sharp corners, 24° slants, gaps instead of outlines) is a Nitpick unless it breaks a theme.
- Updater calls outside `src/update/tauriUpdater.ts`, or an update installed during a scan (ADR 0035).

### Contracts between parts

- **IPC:** a Rust `serde` struct or command changed without the mirror in `src/ipc/types.ts` and the wrapper in `src/ipc/`, or vice versa. Blocker: the app compiles on both sides and fails at runtime.
- **Scan schema:** a change to `schema/scan.v1.json` or `src/session/exportScan.ts` output without a version bump per ADR 0008, updated goldens, and a note to update the optimizer's import mapper and tell Tacet Lab's developer (ADR 0037).
- **Import sites:** a change to `IMPORT_SITES` in `src/feedback/links.ts` without the exact URL in the opener scope in `src-tauri/capabilities/default.json`, and ADR 0037.
- **Tauri versions:** the `@tauri-apps/api` / `@tauri-apps/cli` npm packages and the `tauri` / `tauri-build` crates in `src-tauri/Cargo.lock` must be on the same major.minor. CI doesn't run `tauri build`, so a mismatch passes CI and breaks the tester and release builds. The same goes for each Tauri plugin's npm package and crate (`@tauri-apps/plugin-updater` vs `tauri-plugin-updater`, and so on). Check with:

  ```bash
  grep -E '"@tauri-apps/[^"]+": "' package.json
  grep -A1 -E '^name = "tauri(-build|-plugin-[a-z-]+)?"$' src-tauri/Cargo.lock
  ```

### Tauri capabilities and security config

- Any change to `src-tauri/capabilities/` or the `security` block of `src-tauri/tauri.conf.json` needs an ADR and the README "What it does" list updated.
- Blockers whatever the ADR says: `shell:allow-execute`, broad `fs` scopes, remote scripts, `unsafe-eval` in `script-src`, wildcard opener URLs where an exact URL works, `dangerousRemoteDomainIpcAccess` or similar.

### Dependencies (including Dependabot PRs)

Call out every change to `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` and `scripts/macos-probe/Cargo.*`:

- A new crate or npm runtime package without a one-line justification in the PR description, or one that touches the OS or network without an ADR → Blocker.
- Crates outside the well-maintained set (`windows`, `objc2-*`, `windows-capture`, `thiserror`, `serde`, `image`) need a reason; dev vs runtime npm section correct; licence compatible with GPL-3.0-or-later (`src-tauri/deny.toml` allow-list).
- Major version bumps: are breaking changes handled? For crates that the platform adapters use (`windows`, `windows-capture`, `objc2-*`), CI compiles and runs the tests, but it doesn't exercise capture, OCR or input against a real game. Ask for a manual watch-mode and auto-mode scan on that OS before release (Should fix if the PR doesn't say it was done).
- A Dependabot group that bumps one side of a pair (Tauri npm vs crate, see above) → Blocker.
- Lockfile changed with no manifest change, or vice versa, unexplained.
- New `postinstall` / `prepare` scripts or changed `scripts` entries; `engines` or `.nvmrc` / `rust-toolchain.toml` changes.
- Run `cargo deny check` (in `src-tauri/`) and `npm audit --omit=dev --audit-level=high` when dependencies change. A failure that already exists on `main` isn't the PR's fault (see step 0).

### GitHub Actions

- `pull_request_target`, untrusted `${{ github.event.* }}` interpolated into `run:`, widened `permissions:`.
- Actions not pinned to a full commit SHA with a version comment (`uses: owner/action@<sha> # vX.Y.Z`). For a Dependabot action bump, check the SHA matches the tag in the comment.
- Changes to signing, the release environment, `secrets.*` usage or the updater manifest (ADR 0011, 0035).
- Jobs that no longer run on both `windows-latest` and `macos-15` where they did before.

### Docs and ADRs

- Architecture change, new dependency, new permission, new network call or schema change without an ADR **and** a `docs/architecture.md` update in the same PR → Blocker.
- New or changed game-screen handling without `docs/screens/<screen>.md` measurements → Should fix.
- Anything user-visible without a `README.md` update in plain language → Should fix.
- New or changed ADR (`docs/adr/`):
  - Number is next in sequence and **not already used on `main`** (`git ls-tree --name-only origin/main docs/adr/`). Parallel branches collide.
  - Has frontmatter (`status`, `date`, `tags`, optional `supersedes` / `superseded_by`) and Context / Decision / Consequences / Guidance / Related sections.
  - Added to the index in `docs/adr/README.md` (no duplicate rows).
  - If it partly or fully replaces an older ADR: old ADR annotated in the same PR (`**Superseded YYYY-MM-DD:** see ADR NNNN` under the stale bullet, or `status: superseded`) and the index's **Superseded by** column updated.
  - An accepted ADR's Decision rewritten in place instead of superseded, or a lasting decision shipped with no ADR → Blocker. Formatting or index slips → Should fix.
- `CLAUDE.md` "Layout" table or "When changing X, also check Y" table out of date with the change.
- Links in changed docs point at files that exist.

### Process

- Branch and PR title follow `docs/conventions.md`: `<type>: <description>` (lowercase, imperative, no trailing period); branch `<type>/[issue-]<slug>`.
- More than one concern in the PR, or a diff well past ~400 changed lines (excluding lockfiles and fixtures) that could be split.
- Security-sensitive changes (capabilities, `safety.rs`, `platform/*/input.rs`, network code, dependencies) not called out as such in the PR description.
- A bug fix without a fixture or test that reproduces the bug.

### Tests

Run what the change touches (skip for untrusted external PRs unless the user approves):

```bash
npm run lint                         # eslint + vue-tsc
npx vitest run tests/<area>.spec.ts  # or npm run test
npm run test:fixtures:tesseract      # extractor, OCR or ROI changes (any OS)
npm run test:fixtures                # adds Vision on macOS

cd src-tauri
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo nextest run --locked           # or cargo test --locked
```

On a Mac, Windows-only code under `cfg(windows)` isn't compiled locally; rely on the PR's `Rust (windows-latest)` check for it and say so. When the Tauri versions or the build config change, also run `npm run tauri build -- --no-bundle`.

Report:

- Failing lint, type check, tests, fixture replay or clippy → Blocker, with the failing test name and the one-line reason.
- New or changed logic with no test exercising it: Blocker for safety, input, navigator, extractor, export and IPC code; Should fix otherwise. Name the untested function or branch.
- Tests deleted, skipped (`.skip`, `.only`, `#[ignore]`) or weakened (assertions removed, goldens blindly updated).
- The fixture accuracy gate (≥ 99% of fields correct) dropping.

### Anything else worth catching

- Bugs: off-by-one in pixel/fraction geometry, wrong rounding, null/undefined not handled, stale reactive state, missing `await`, unhandled promise rejections, leaked listeners, workers, timers or pinned frames.
- Leftover `console.log`, `dbg!`, `println!`, `debugger`, commented-out code, TODOs without an issue.
- Logging that could include OCR text from outside the echo panel, the in-game name, or file paths with the user's name.
- Accessibility regressions in new UI (missing labels, clickable divs, no keyboard access).
- Files that look accidentally committed (build output, unmasked captures, `fixtures/raw/`, local config, large binaries).

## 2. Severity

- **Blocker**: must be fixed before merge. Security or privacy breach, hard-rule violation, unsafe input path, wrong or silently guessed fields, broken build, tests or release build, unjustified dependency, missing ADR for something that requires one, IPC or schema contract broken, missing tests for safety/input/extractor logic.
- **Should fix**: a real problem that wouldn't break anything today but will mislead someone or cost something later, so it belongs in this PR. Docs or ADRs out of sync with the code, untested platform-adapter bump, test gaps in non-critical code, misleading names, accessibility issues, a pre-existing problem the PR makes worse.
- **Nitpick**: purely cosmetic, fine to skip. Formatting, comment wording, minor naming preference, small cleanup with no behavioural or reader impact.

When a finding sits between two levels, pick the lower one unless you can say concretely what goes wrong. If a finding is none of these, drop it. Verify each finding against the actual code before including it: a wrong Blocker costs more than a missed Nitpick.

## 3. Output format

One markdown body, exactly this shape. Omit a section if it has no findings. If there are no findings at all, the whole body is: `No blockers, should-fix items or nitpicks found.`

```markdown
## Blockers

1. **<short title>**: `path/to/file.rs:123`
   <Plain-English explanation of what's wrong and what happens because of it, then what to do instead. 1–4 sentences.>

## Should fix

1. **<short title>**: `path/to/file.ts`
   <Plain-English explanation and suggested fix.>

## Nitpicks

1. **<short title>**: `path/to/file.vue`
   <Plain-English explanation and suggested fix.>
```

Writing rules:

- Plain English, written for a person who reads TypeScript, not Rust. No jargon dumps, no "LGTM", no praise, no restating the PR description, no "consider maybe possibly".
- One finding per item; group repeated instances of the same issue into one item listing every location.
- Order within each section: most severe or impactful first.

## 4. Delivering it

- **Local / branch review:** print the body in the terminal. Don't post anything.
- **PR review:** show the body, then ask before posting unless `--post` was given. Post it as a single body comment, never inline comments, and never an approve / request-changes verdict unless the user asks:

  ```bash
  # write the body to a file in the scratchpad, then
  gh pr comment <N> --body-file <path>
  ```

  If `gh` isn't installed or authenticated, give the user the body to paste and say so.
- Outside the body, tell the user anything they need that isn't a finding: checks that failed because of `main`, what you couldn't run (Windows-only code on a Mac, an external PR you didn't build), and any manual test they should do before release.
