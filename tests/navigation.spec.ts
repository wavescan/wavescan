import { beforeEach, describe, expect, it } from "vitest";
import { go, goReport, goScan, navigation } from "@/ui/navigation";

describe("navigation during capture", () => {
  beforeEach(() => {
    navigation.busy = false;
    navigation.view = "home";
    navigation.scanMode = "watch";
    navigation.report = { kind: "misread" };
    navigation.lastAutoResult = null;
  });

  it.each(["scan", "diagnostics"] as const)("keeps the %s screen while busy", (view) => {
    go(view);
    navigation.busy = true;

    go("settings");
    go("home");
    go("review");
    goScan("auto");
    goReport({ kind: "misread", echoId: "echo-1" });

    expect(navigation.view).toBe(view);
    expect(navigation.scanMode).toBe("watch");
    expect(navigation.report).toEqual({ kind: "misread" });
    go(view);
    expect(navigation.view).toBe(view);

    navigation.busy = false;
    go("settings");
    expect(navigation.view).toBe("settings");
  });

  it("allows navigation and targeted links when not busy", () => {
    go("diagnostics");
    expect(navigation.view).toBe("diagnostics");
    goScan("auto");
    expect(navigation.view).toBe("scan");
    expect(navigation.scanMode).toBe("auto");
    goReport({ kind: "misread", echoId: "echo-1" });
    expect(navigation.view).toBe("report");
    expect(navigation.report).toEqual({ kind: "misread", echoId: "echo-1" });
    go("home");
    expect(navigation.view).toBe("home");
  });
});
