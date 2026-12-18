---
status: accepted
date: 2026-12-14
tags: [capture, windows, hdr, ocr]
supersedes: [5]
---

# 39. Opt-in Windows HDR capture normalized to BGRA8

## Context

Wavescan's capture and OCR pipeline uses tightly packed BGRA8 frames. Windows Graphics Capture can also provide linear scRGB frames as RGBA16F. Treating those HDR values as ordinary 8-bit colour can distort the image and reduce OCR reliability.

The capture layer should support HDR without teaching the scanner, OCR engines, frame sampling, or export code about a second pixel format.

## Decision

- Keep capture scoped to the game window through Windows Graphics Capture. Do not add desktop or display capture.
- Keep SDR as the default. Existing callers that omit color options continue to request the original BGRA8 path.
- On Windows, explicit HDR capture requests `ColorFormat::Rgba16F` and normalizes each frame to the existing BGRA8 format at the WGC adapter boundary.
- Normalize scRGB using a session-specific reference white and a luminance-preserving highlight shoulder. Alpha is treated as opaque; floating-point pixels never leave the adapter.
- Automatic mode identifies the monitor containing the game window, reads its active DXGI output color space, and by default obtains Windows SDR reference white through display configuration APIs. An explicit custom reference white (80–480 nits) replaces that lookup only for a detected HDR output; SDR ignores it. The custom value never forces HDR or changes Windows settings. A Windows reference outside the supported range stops capture with guidance to choose a custom reference. This range is an application limit.
- If the monitor, output color space, display topology, or (when using the system reference) SDR reference white cannot be identified confidently, automatic mode returns an error. It does not guess or silently select HDR.
- Manual HDR accepts an explicit reference-white value, clamped to the supported 80–480 nit range.
- macOS and other non-Windows adapters remain SDR-only. Explicit HDR or automatic mode requests return `Unsupported`.
- No Windows display settings are changed. Capture remains window-only, in-memory, and subject to the existing User ID masking rules.
- Settings → Scanning exposes SDR (default), Automatic (Windows), and manual HDR (80–480 nits) only on Windows. The preference is local to this PC. Watch, Auto scan and Diagnostics share the same capture-start policy. Auto resolves the display on every capture start, and the UI confirms HDR and the actual normalization reference before any OCR or game input. A confirmed value is remembered; a changed value or reference source asks again. Existing preferences default to the system reference. Rejecting HDR selects and remembers SDR, restarts capture in SDR, and never changes Windows settings. Cancelling stops capture, preserves the saved preference and skips OCR and input. The UI treats cancellation as a user choice and offers no error report.

## Consequences

- The rest of Wavescan continues to receive BGRA8 frames. OCR, frame sampling, and scanner logic remain color-mode agnostic.
- Existing SDR behaviour is unchanged unless a caller explicitly requests another mode.
- Automatic detection is intentionally fail-closed. Users with unsupported or ambiguous display configurations can continue using SDR.
- Windows-specific display APIs and HDR conversion are isolated under `platform/windows/`. No new runtime dependency is introduced.

## Guidance

- Keep DXGI and Windows display configuration calls inside `platform/windows/display_color.rs`.
- Keep scRGB conversion and tone mapping inside `platform/windows/hdr.rs`.
- Preserve the existing BGRA8 `Frame` contract. Never pass RGBA16F into OCR, IPC, or saved data.
- Test half-float decoding, invalid values, channel order, dimensions, reference-white scaling, and tone-map behaviour without HDR hardware.
- Verify the Windows build and real HDR output on hardware. Windows SDR reference white is not the monitor's peak luminance, nor necessarily the best OCR normalization reference. Live testing on one display found improved Tesseract substat recognition with a custom reference; no universal custom default is inferred.
- The remembered reference white is consent, not proof of correct OCR calibration or a unique display identity. Users can reset confirmation or choose manual HDR or SDR. Stop and restart capture after moving the game between displays or changing HDR. Live changes during an active capture are not detected by this implementation.

## Related

- [ADR 0003](./0003-rust-adapters-ts-brain-split.md) — OS adapters and scanner logic.
- [ADR 0005](./0005-window-capture-wgc-and-screencapturekit.md) — window-only capture.
- [ADR 0026](./0026-crop-windows-captures-to-the-client-area.md) — Windows client-area cropping.
