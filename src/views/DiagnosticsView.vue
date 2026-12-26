<script setup lang="ts">
import { onBeforeUnmount, ref } from "vue";
import {
  armAutoMode,
  autoClick,
  autoFocusGame,
  disarmAutoMode,
  errorKind,
  errorMessage,
  findGameWindow,
  getCapturePreview,
  getCaptureStatus,
  getWindowCandidates,
  ocrRegion,
  sampleRegions,
  stopCapture,
} from "@/ipc/commands";
import { startConfiguredCapture } from "@/settings/captureStart";
import { readEchoRegions, readEngineName } from "@/ocr/appReader";
import type { AppInfo } from "@/ipc/types";
import type { GameDataInfo } from "@/data/scannerData";
import { drawOverlay, overlayBoxes } from "@/diagnostics/overlay";
import { decodePreview, type DecodedPreview } from "@/diagnostics/preview";
import { INPUT_TEST_TARGETS, OCR_TEST_REGIONS } from "@/diagnostics/regions";
import { CONFIRMATION_PHRASE, runInputTest } from "@/diagnostics/inputTest";
import { readEchoForDiagnostics } from "@/diagnostics/echoRead";
import { navigation } from "@/ui/navigation";
import {
  buildReport,
  formatReport,
  type Check,
  type DiagnosticsInput,
  type Outcome,
} from "@/diagnostics/report";

const props = defineProps<{ info: AppInfo | null; gameData: GameDataInfo | null }>();

const running = ref(false);
const step = ref("");
const checks = ref<Check[]>([]);
const reportText = ref("");
const copied = ref(false);
const canvas = ref<HTMLCanvasElement | null>(null);
/** The last preview (User ID already masked by Rust), kept so the boxes can be toggled. */
let lastPreview: DecodedPreview | null = null;
/** True once a preview has been drawn (`lastPreview` itself isn't reactive). */
const lastPreviewShown = ref(false);
const showRegions = ref(true);
const pictureCopied = ref(false);
const confirmation = ref("");
const inputRunning = ref(false);
/** The last diagnostics run, so the input test can add to the same report. */
let lastInput: DiagnosticsInput | null = null;

/** Capture frame rate requested while diagnosing (enough to measure, light on the GPU). */
const DIAGNOSTIC_FPS = 30;
/** How long to let frames arrive before measuring the frame rate. */
const WARMUP_MS = 2000;

async function attempt<T>(work: () => Promise<T>): Promise<Outcome<T>> {
  try {
    return { ok: true, value: await work() };
  } catch (error) {
    return { ok: false, error: errorMessage(error), kind: errorKind(error) };
  }
}

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

async function drawPreview() {
  const target = canvas.value;
  if (!target) return;
  lastPreview = decodePreview(await getCapturePreview(target.clientWidth || 640));
  lastPreviewShown.value = true;
  repaint();
}

/** Draws the last preview, with the boxes Wavescan reads on top when they're switched on. */
function repaint() {
  const target = canvas.value;
  const preview = lastPreview;
  if (!target || !preview) return;
  target.width = preview.width;
  target.height = preview.height;
  const context = target.getContext("2d");
  if (!context) return;
  context.putImageData(new ImageData(preview.rgba, preview.width, preview.height), 0, 0);
  if (showRegions.value) {
    const size = { width: preview.width, height: preview.height };
    drawOverlay(context, overlayBoxes(size), preview.width, preview.height);
  }
  pictureCopied.value = false;
}

/** Copies the preview as shown (masked, with or without boxes) for a bug report. */
async function copyPicture() {
  const target = canvas.value;
  if (!target) return;
  try {
    const blob = await new Promise<Blob | null>((resolve) => target.toBlob(resolve, "image/png"));
    if (!blob) throw new Error("no picture");
    await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
    pictureCopied.value = true;
  } catch {
    pictureCopied.value = false;
  }
}

function publish(input: DiagnosticsInput) {
  lastInput = input;
  const report = buildReport(input);
  checks.value = report.checks;
  reportText.value = formatReport(report);
}

async function run() {
  if (running.value || inputRunning.value) return;
  running.value = true;
  navigation.busy = true;
  copied.value = false;
  const input: DiagnosticsInput = {
    app: props.info,
    gameData: props.gameData,
    userAgent: navigator.userAgent,
    window: null,
    candidates: [],
    capture: null,
    ocr: [],
    echoRead: null,
    input: lastInput?.input ?? null,
  };
  try {
    step.value = "Looking for the game window…";
    input.window = await attempt(findGameWindow);
    const candidates = await attempt(getWindowCandidates);
    input.candidates = candidates.ok ? candidates.value : [];

    if (input.window.ok) {
      step.value = "Capturing the game for a couple of seconds…";
      const started = await attempt(() => startConfiguredCapture(DIAGNOSTIC_FPS, props.info?.platform ?? null));
      if (started.ok && started.value === null) return;
      if (started.ok) {
        await sleep(WARMUP_MS);
        input.capture = await attempt(getCaptureStatus);
        await attempt(drawPreview);

        for (const test of OCR_TEST_REGIONS) {
          step.value = `Reading text: ${test.label}…`;
          input.ocr.push({
            id: test.id,
            label: test.label,
            outcome: await attempt(() => ocrRegion(test.region)),
          });
        }
        const frame = input.capture.ok ? input.capture.value.frame : null;
        if (frame) {
          step.value = "Reading the selected echo like a scan…";
          input.echoRead = await attempt(() =>
            readEchoForDiagnostics(
              { sampleRegions, readRegions: readEchoRegions, engineName: readEngineName, now: () => performance.now() },
              frame,
            ),
          );
        }
      } else {
        input.capture = started;
      }
    }
  } finally {
    await attempt(stopCapture);
    publish(input);
    step.value = "";
    running.value = false;
    navigation.busy = false;
  }
}

const PANEL = OCR_TEST_REGIONS.find((r) => r.id === "echo-panel")?.region;

async function runClickTest() {
  if (!lastInput || !PANEL || running.value || inputRunning.value) return;
  const panel = PANEL;
  inputRunning.value = true;
  navigation.busy = true;
  copied.value = false;
  try {
    const started = await attempt(() => startConfiguredCapture(DIAGNOSTIC_FPS, props.info?.platform ?? null));
    if (started.ok && started.value === null) return;
    const result = started.ok
      ? await runInputTest(
          {
            arm: armAutoMode,
            focusGame: autoFocusGame,
            click: autoClick,
            disarm: disarmAutoMode,
            readPanel: async () => (await ocrRegion(panel)).lines.map((l) => l.text).join("\n"),
            sleep,
            errorMessage,
          },
          confirmation.value,
          INPUT_TEST_TARGETS,
        )
      : { outcome: "error" as const, detail: started.error, clicks: 0 };
    publish({ ...lastInput, input: result });
  } finally {
    await attempt(stopCapture);
    confirmation.value = "";
    inputRunning.value = false;
    navigation.busy = false;
  }
}

async function copyReport() {
  try {
    await navigator.clipboard.writeText(reportText.value);
    copied.value = true;
  } catch {
    copied.value = false;
  }
}

onBeforeUnmount(() => {
  void attempt(stopCapture);
});

/** Each check's result tag and its slanted status mark. */
const badge: Record<Check["status"], string> = {
  pass: "badge-success",
  warn: "badge-warning",
  fail: "badge-error",
  skipped: "badge-ghost",
};
const mark: Record<Check["status"], string> = {
  pass: "status-mark",
  warn: "status-mark status-mark-warning",
  fail: "status-mark bg-error",
  skipped: "status-mark bg-base-content/25",
};
</script>

<template>
  <div class="mx-auto w-full max-w-3xl rounded-box bg-base-100">
    <div class="flex flex-col gap-4 p-6">
      <h1 class="font-title text-3xl">
        Diagnostics
      </h1>

      <ol class="list-decimal list-inside text-sm opacity-80 space-y-1">
        <li>Open Wuthering Waves and go to <strong>Bag → Echoes</strong>.</li>
        <li>Click any echo so its details show on the right.</li>
        <li>Come back here and press <strong>Run</strong>. The game must not be minimised.</li>
      </ol>
      <p class="text-xs opacity-70">
        Wavescan only looks at the game window and never clicks anything here. Your User ID is
        blacked out in the preview, and the report contains no pictures.
      </p>

      <div class="flex items-center gap-3">
        <button
          class="btn btn-primary"
          :disabled="running || inputRunning"
          @click="run"
        >
          {{ running ? "Running…" : "Run" }}
        </button>
        <span
          v-if="step"
          class="text-sm opacity-80"
        >{{ step }}</span>
      </div>

      <ul
        v-if="checks.length"
        class="flex flex-col"
      >
        <li
          v-for="check in checks"
          :key="check.id"
          class="grid grid-cols-[1.25rem_1fr_auto] items-center gap-3 border-b border-base-300 py-2.5 text-sm"
        >
          <span
            :class="mark[check.status]"
            aria-hidden="true"
          />
          <span class="flex flex-col">
            <strong>{{ check.label }}</strong>
            <span class="text-xs opacity-75">{{ check.detail }}</span>
          </span>
          <span
            class="badge badge-outline badge-sm"
            :class="badge[check.status]"
          >{{ check.status }}</span>
        </li>
      </ul>

      <div
        v-if="checks.length && lastPreviewShown"
        class="flex flex-wrap items-center gap-3 text-sm"
      >
        <label class="label cursor-pointer gap-2">
          <input
            v-model="showRegions"
            type="checkbox"
            class="checkbox checkbox-sm"
            @change="repaint"
          >
          <span>Show what Wavescan reads</span>
        </label>
        <button
          class="btn btn-sm"
          @click="copyPicture"
        >
          {{ pictureCopied ? "Copied ✓" : "Copy picture" }}
        </button>
        <span
          v-if="showRegions"
          class="text-xs opacity-70"
        >
          Green: text it reads. Blue: icons it compares. Dashed: where it watches for changes.
          Red: your User ID, blacked out and never read. On Bag → Echoes, each box should sit
          on its text.
        </span>
      </div>
      <canvas
        ref="canvas"
        class="w-full rounded-[2px] bg-base-200"
        :class="{ hidden: !checks.length }"
      />

      <div
        v-if="checks.length"
        class="edge-warning space-y-3 p-4"
      >
        <h2 class="font-title text-lg">
          Optional: click test (for auto mode)
        </h2>
        <p class="text-sm">
          This checks whether Wavescan's clicks reach the game. It brings the game to the
          front and clicks two echoes in your Bag grid. That only selects them; nothing is
          changed, upgraded or discarded.
        </p>
        <p class="text-sm">
          <strong>Fair Play:</strong> Kuro Games' Fair Play Policy prohibits third-party tools
          and macros. Clicking for you could be seen as a macro, so there is some risk to your
          account. Watch mode never clicks. Only continue if you accept that risk.
        </p>
        <label class="form-control w-full max-w-xs">
          <span class="label-text text-sm">Type <strong>{{ CONFIRMATION_PHRASE }}</strong> to continue</span>
          <input
            v-model="confirmation"
            type="text"
            class="input input-bordered input-sm"
            autocomplete="off"
            :disabled="inputRunning || running"
          >
        </label>
        <p class="text-xs opacity-70">
          Don't touch the mouse during the test: moving it stops Wavescan immediately.
        </p>
        <button
          class="btn btn-outline btn-warning btn-sm"
          :disabled="inputRunning || running || confirmation.trim().toLowerCase() !== CONFIRMATION_PHRASE.toLowerCase()"
          @click="runClickTest"
        >
          {{ inputRunning ? "Testing…" : "Run click test" }}
        </button>
      </div>

      <div
        v-if="reportText"
        class="space-y-2"
      >
        <div class="flex items-center justify-between gap-3">
          <h2 class="section-title flex-1">
            <strong>Report</strong>
          </h2>
          <button
            class="btn btn-sm"
            @click="copyReport"
          >
            {{ copied ? "Copied ✓" : "Copy report" }}
          </button>
        </div>
        <textarea
          class="textarea textarea-bordered w-full font-mono text-xs h-48"
          readonly
          :value="reportText"
        />
      </div>
    </div>
  </div>
</template>
