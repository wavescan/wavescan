import { reactive } from "vue";
import type { CaptureColorMode } from "@/ipc/types";
import type { KeyValueStorage } from "@/review/scanStore";

export const CAPTURE_COLOR_KEY = "wavescan.captureColor.v1";
// Keep these in sync with the capture limits in src-tauri/src/traits.rs.
export const MIN_HDR_WHITE_NITS = 80;
export const MAX_HDR_WHITE_NITS = 400;
export const DEFAULT_HDR_WHITE = 200;

export interface CapturePreference {
  mode: CaptureColorMode;
  whiteNits: number;
  autoWhiteSource: "system" | "custom";
  /** Consent at this reference white, not a monitor identity or calibration. */
  confirmedAutoWhite: number | null;
}

export function validWhite(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= MIN_HDR_WHITE_NITS && value <= MAX_HDR_WHITE_NITS;
}

export function parseCapturePreference(text: string | null): CapturePreference {
  try {
    const saved = JSON.parse(text ?? "null") as Partial<Record<keyof CapturePreference, unknown>> | null;
    const mode = saved?.mode === "auto" || saved?.mode === "hdr" ? saved.mode : "sdr";
    return {
      mode,
      whiteNits: validWhite(saved?.whiteNits) ? saved.whiteNits : DEFAULT_HDR_WHITE,
      autoWhiteSource: saved?.autoWhiteSource === "custom" && validWhite(saved.whiteNits) ? "custom" : "system",
      confirmedAutoWhite: mode === "auto" && validWhite(saved?.confirmedAutoWhite) &&
        (saved.autoWhiteSource !== "custom" || saved.confirmedAutoWhite === saved.whiteNits)
        ? saved.confirmedAutoWhite : null,
    };
  } catch {
    return { mode: "sdr", whiteNits: DEFAULT_HDR_WHITE, autoWhiteSource: "system", confirmedAutoWhite: null };
  }
}

export function createCapturePreferences(storage: KeyValueStorage | null) {
  function read() {
    try {
      return parseCapturePreference(storage?.getItem(CAPTURE_COLOR_KEY) ?? null);
    } catch {
      return parseCapturePreference(null);
    }
  }

  const current = reactive(read());

  function save() {
    try {
      storage?.setItem(CAPTURE_COLOR_KEY, JSON.stringify(current));
    } catch {
      // The preference still works until the app closes.
    }
  }

  return {
    current: current as Readonly<CapturePreference>,
    setMode(mode: CaptureColorMode) {
      if (current.mode !== mode) current.confirmedAutoWhite = null;
      current.mode = mode;
      save();
    },
    setAutoWhiteSource(source: CapturePreference["autoWhiteSource"]) {
      if (current.autoWhiteSource !== source) current.confirmedAutoWhite = null;
      current.autoWhiteSource = source;
      save();
    },
    setWhite(whiteNits: number) {
      if (!validWhite(whiteNits)) return;
      if (current.whiteNits !== whiteNits && current.autoWhiteSource === "custom") current.confirmedAutoWhite = null;
      current.whiteNits = whiteNits;
      save();
    },
    rememberAuto(whiteNits: number | null) {
      current.confirmedAutoWhite = current.mode === "auto" && validWhite(whiteNits) ? whiteNits : null;
      save();
    },
  };
}

function browserStorage(): KeyValueStorage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

export const capturePreferences = createCapturePreferences(browserStorage());
