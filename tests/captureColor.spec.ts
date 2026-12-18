import { describe, expect, it, vi } from "vitest";
import { CAPTURE_COLOR_KEY, createCapturePreferences, parseCapturePreference } from "@/settings/captureColor";
import { startWithPreference, type HdrDecision } from "@/settings/captureStart";
import type { CaptureColorMode, CaptureStatus } from "@/ipc/types";

function setup(mode: CaptureColorMode = "auto") {
  const saved = new Map<string, string>();
  const storage = {
    getItem: (key: string) => saved.get(key) ?? null,
    setItem: (key: string, value: string) => { saved.set(key, value); },
    removeItem: (key: string) => { saved.delete(key); },
  };
  const preferences = createCapturePreferences(storage);
  preferences.setMode(mode);
  const detected: Pick<CaptureStatus, "running" | "color_mode" | "hdr_white_nits"> = {
    running: true, color_mode: "hdr", hdr_white_nits: 280,
  };
  const deps = {
    start: vi.fn< (fps: number, mode?: CaptureColorMode, whiteNits?: number) => Promise<string> >(async () => "game"),
    stop: vi.fn(async () => undefined),
    status: vi.fn(async () => detected),
    confirm: vi.fn<(white: number) => Promise<HdrDecision>>(async () => "hdr"),
  };
  return { preferences, deps, detected, storage, saved };
}

describe("capture preferences", () => {
  it("defaults to SDR and rejects damaged values", () => {
    const defaults = { mode: "sdr", whiteNits: 200, autoWhiteSource: "system", confirmedAutoWhite: null };
    expect(parseCapturePreference(null)).toEqual(defaults);
    expect(parseCapturePreference("broken")).toEqual(defaults);
    expect(parseCapturePreference('{"mode":"bad","whiteNits":1000,"confirmedAutoWhite":280}')).toEqual(defaults);
  });

  it("remembers manual calibration and resets consent on a mode change", () => {
    const { preferences, storage } = setup();
    preferences.rememberAuto(280);
    expect(createCapturePreferences(storage).current.confirmedAutoWhite).toBe(280);
    preferences.setMode("hdr");
    preferences.setWhite(350);
    preferences.setWhite(481);
    expect(createCapturePreferences(storage).current).toEqual({ mode: "hdr", whiteNits: 350, autoWhiteSource: "system", confirmedAutoWhite: null });
    preferences.setMode("auto");
    expect(preferences.current.confirmedAutoWhite).toBeNull();
  });

  it("loads older preferences with system reference and persists custom calibration", () => {
    expect(parseCapturePreference('{"mode":"auto","whiteNits":350,"confirmedAutoWhite":280}').autoWhiteSource).toBe("system");
    const { preferences, storage } = setup();
    preferences.setWhite(350);
    preferences.rememberAuto(280);
    preferences.setAutoWhiteSource("custom");
    expect(preferences.current.confirmedAutoWhite).toBeNull();
    preferences.rememberAuto(350);
    expect(createCapturePreferences(storage).current).toEqual({
      mode: "auto", whiteNits: 350, autoWhiteSource: "custom", confirmedAutoWhite: 350,
    });
    preferences.setWhite(340);
    expect(preferences.current.confirmedAutoWhite).toBeNull();
    preferences.rememberAuto(340);
    preferences.setAutoWhiteSource("system");
    expect(preferences.current.confirmedAutoWhite).toBeNull();
  });

  it("can reset confirmation explicitly", () => {
    const { preferences, saved } = setup();
    preferences.rememberAuto(280);
    preferences.rememberAuto(null);
    expect(parseCapturePreference(saved.get(CAPTURE_COLOR_KEY) ?? null).confirmedAutoWhite).toBeNull();
  });

  it("still works with blocked storage", () => {
    const blocked = () => { throw new Error("blocked"); };
    const preferences = createCapturePreferences({ getItem: blocked, setItem: blocked, removeItem: blocked });
    preferences.setMode("hdr");
    preferences.setWhite(350);
    expect(preferences.current.whiteNits).toBe(350);
  });
});

describe("capture start policy", () => {
  it("keeps SDR and non-Windows callers on the original path", async () => {
    const { preferences, deps } = setup("hdr");
    await startWithPreference(15, "macos", preferences, deps);
    preferences.setMode("sdr");
    await startWithPreference(15, "windows", preferences, deps);
    expect(deps.start.mock.calls).toEqual([[15], [15]]);
    expect(deps.status).not.toHaveBeenCalled();
    expect(deps.confirm).not.toHaveBeenCalled();
  });

  it("accepts the upper end of the Windows range and remembers consent at 480 nits", async () => {
    const { preferences, deps, detected, storage } = setup();
    detected.hdr_white_nits = 480;
    await expect(startWithPreference(15, "windows", preferences, deps)).resolves.toBe("game");
    expect(deps.confirm).toHaveBeenCalledWith(480);
    expect(createCapturePreferences(storage).current.confirmedAutoWhite).toBe(480);
    preferences.setWhite(480);
    preferences.setWhite(481);
    expect(createCapturePreferences(storage).current.whiteNits).toBe(480);
  });

  it("rejects an out-of-range Windows reference before the confirmation prompt", async () => {
    const { preferences, deps, detected } = setup();
    detected.hdr_white_nits = 481;
    await expect(startWithPreference(15, "windows", preferences, deps)).rejects.toThrow("Couldn't confirm");
    expect(deps.confirm).not.toHaveBeenCalled();
    expect(deps.stop).toHaveBeenCalledTimes(1);
  });

  it("passes manual reference white without asking for confirmation", async () => {
    const { preferences, deps } = setup("hdr");
    preferences.setWhite(350);
    await startWithPreference(15, "windows", preferences, deps);
    expect(deps.start).toHaveBeenCalledWith(15, "hdr", 350);
    expect(deps.confirm).not.toHaveBeenCalled();
  });

  it("does not ask when automatic detection resolves SDR", async () => {
    const { preferences, deps, detected } = setup();
    detected.color_mode = "sdr";
    detected.hdr_white_nits = null;
    await startWithPreference(15, "windows", preferences, deps);
    expect(deps.confirm).not.toHaveBeenCalled();
    expect(preferences.current.mode).toBe("auto");
  });

  it("uses custom normalization without forcing HDR when Auto detects SDR", async () => {
    const { preferences, deps, detected } = setup();
    preferences.setWhite(350);
    preferences.setAutoWhiteSource("custom");
    detected.color_mode = "sdr";
    detected.hdr_white_nits = null;
    await startWithPreference(15, "windows", preferences, deps);
    expect(deps.start).toHaveBeenCalledWith(15, "auto", 350);
    expect(deps.confirm).not.toHaveBeenCalled();
  });

  it("confirms the applied custom reference and remembers it", async () => {
    const { preferences, deps, detected } = setup();
    preferences.setWhite(350);
    preferences.setAutoWhiteSource("custom");
    detected.hdr_white_nits = 350;
    await startWithPreference(15, "windows", preferences, deps);
    expect(deps.start).toHaveBeenCalledWith(15, "auto", 350);
    expect(deps.confirm).toHaveBeenCalledWith(350);
    await startWithPreference(15, "windows", preferences, deps);
    expect(deps.confirm).toHaveBeenCalledTimes(1);
  });

  it("stops if the custom HDR reference was not applied", async () => {
    const { preferences, deps } = setup();
    preferences.setWhite(350);
    preferences.setAutoWhiteSource("custom");
    await expect(startWithPreference(15, "windows", preferences, deps)).rejects.toThrow("did not apply");
    expect(deps.stop).toHaveBeenCalledTimes(1);
    expect(deps.confirm).not.toHaveBeenCalled();
  });

  it("waits for consent, remembers it, and asks again for a different reference white", async () => {
    const { preferences, deps, detected } = setup();
    let decide: (decision: HdrDecision) => void = () => {};
    deps.confirm.mockImplementationOnce(() => new Promise((resolve) => { decide = resolve; }));
    const done = vi.fn();
    const starting = startWithPreference(15, "windows", preferences, deps).then(done);
    await vi.waitFor(() => expect(deps.confirm).toHaveBeenCalledWith(280));
    expect(done).not.toHaveBeenCalled();
    decide("hdr");
    await starting;
    expect(preferences.current.confirmedAutoWhite).toBe(280);
    await startWithPreference(15, "windows", preferences, deps);
    expect(deps.confirm).toHaveBeenCalledTimes(1);
    detected.hdr_white_nits = 350;
    await startWithPreference(15, "windows", preferences, deps);
    expect(deps.confirm).toHaveBeenCalledWith(350);
  });

  it("restarts capture in SDR and remembers a rejection", async () => {
    const { preferences, deps } = setup();
    deps.confirm.mockResolvedValue("sdr");
    await startWithPreference(15, "windows", preferences, deps);
    expect(deps.start.mock.calls).toEqual([[15, "auto"], [15]]);
    expect(deps.stop).toHaveBeenCalledTimes(1);
    expect(preferences.current.mode).toBe("sdr");
  });

  it("stops on cancellation without persisting consent", async () => {
    const { preferences, deps } = setup();
    deps.confirm.mockResolvedValue("cancel");
    await expect(startWithPreference(15, "windows", preferences, deps)).resolves.toBeNull();
    expect(deps.start).toHaveBeenCalledTimes(1);
    expect(deps.stop).toHaveBeenCalledTimes(1);
    expect(preferences.current).toEqual({ mode: "auto", whiteNits: 200, autoWhiteSource: "system", confirmedAutoWhite: null });
  });

  it("fails closed when the resolved HDR metadata is missing", async () => {
    const { preferences, deps, detected } = setup();
    detected.hdr_white_nits = null;
    await expect(startWithPreference(15, "windows", preferences, deps)).rejects.toThrow("Couldn't confirm");
    expect(deps.stop).toHaveBeenCalledTimes(1);
    expect(deps.confirm).not.toHaveBeenCalled();
  });

  it("cleans up if automatic detection fails rather than guessing a mode", async () => {
    const { preferences, deps } = setup();
    deps.start.mockRejectedValueOnce(new Error("detection failed"));
    await expect(startWithPreference(15, "windows", preferences, deps)).rejects.toThrow("detection failed");
    expect(deps.stop).toHaveBeenCalledTimes(1);
    expect(deps.start).toHaveBeenCalledTimes(1);
  });
});
