import { ref } from "vue";
import { getCaptureStatus, startCapture, stopCapture } from "@/ipc/commands";
import type { AppInfo, CaptureColorMode, CaptureStatus } from "@/ipc/types";
import { capturePreferences, validWhite, type createCapturePreferences } from "./captureColor";

export type HdrDecision = "hdr" | "sdr" | "cancel";
type Preferences = ReturnType<typeof createCapturePreferences>;

interface CaptureStartDeps<T> {
  start(maxFps: number, mode?: CaptureColorMode, whiteNits?: number): Promise<T>;
  stop(): Promise<unknown>;
  status(): Promise<Pick<CaptureStatus, "running" | "color_mode" | "hdr_white_nits">>;
  confirm(whiteNits: number): Promise<HdrDecision>;
}

/** Await before OCR or game input. A null result means the user cancelled and capture stopped. */
export async function startWithPreference<T>(
  maxFps: number,
  platform: AppInfo["platform"] | null,
  preferences: Preferences,
  deps: CaptureStartDeps<T>,
): Promise<T | null> {
  const { mode, whiteNits, autoWhiteSource, confirmedAutoWhite } = preferences.current;
  if (platform !== "windows" || mode === "sdr") return deps.start(maxFps);
  if (mode === "hdr") return deps.start(maxFps, "hdr", whiteNits);

  try {
    const game = autoWhiteSource === "custom"
      ? await deps.start(maxFps, "auto", whiteNits)
      : await deps.start(maxFps, "auto");
    const status = await deps.status();
    if (!status.running) throw new Error("Capture stopped before HDR detection could be confirmed.");
    if (status.color_mode === "sdr") return game;
    const detectedWhite = status.hdr_white_nits;
    if (status.color_mode !== "hdr" || !validWhite(detectedWhite)) {
      throw new Error("Couldn't confirm the detected capture colour. Choose SDR or manual HDR in Settings.");
    }
    if (autoWhiteSource === "custom" && detectedWhite !== whiteNits) {
      throw new Error("Capture did not apply the custom HDR reference white.");
    }
    if (confirmedAutoWhite === detectedWhite) return game;

    const decision = await deps.confirm(detectedWhite);
    if (decision === "hdr") {
      preferences.rememberAuto(detectedWhite);
      return game;
    }
    if (decision === "sdr") {
      preferences.setMode("sdr");
      await deps.stop();
      return await deps.start(maxFps);
    }
    await deps.stop();
    return null;
  } catch (error) {
    await deps.stop().catch(() => undefined);
    throw error;
  }
}

export const pendingHdrWhite = ref<number | null>(null);
let finish: ((decision: HdrDecision) => void) | null = null;

function confirmHdr(whiteNits: number): Promise<HdrDecision> {
  if (finish) return Promise.reject(new Error("An HDR confirmation is already open."));
  return new Promise((resolve) => {
    finish = resolve;
    pendingHdrWhite.value = whiteNits;
  });
}

export function resolveHdrConfirmation(decision: HdrDecision): void {
  const resolve = finish;
  finish = null;
  pendingHdrWhite.value = null;
  resolve?.(decision);
}

export function startConfiguredCapture(maxFps: number, platform: AppInfo["platform"] | null) {
  return startWithPreference(maxFps, platform, capturePreferences, {
    start: startCapture,
    stop: stopCapture,
    status: getCaptureStatus,
    confirm: confirmHdr,
  });
}
