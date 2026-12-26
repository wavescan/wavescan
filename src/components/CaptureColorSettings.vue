<script setup lang="ts">
import type { CaptureColorMode } from "@/ipc/types";
import { capturePreferences, MAX_HDR_WHITE_NITS, MIN_HDR_WHITE_NITS } from "@/settings/captureColor";

const current = capturePreferences.current;
const modes: { value: CaptureColorMode; label: string }[] = [
  { value: "sdr", label: "SDR (default)" },
  { value: "auto", label: "Automatic (Windows)" },
  { value: "hdr", label: "HDR (manual)" },
];
const details: Record<CaptureColorMode, string> = {
  sdr: "The original capture path. Turn off HDR in the game.",
  auto: "Detect HDR or SDR on the game's display. Confirm HDR before scanning.",
  hdr: "Use HDR capture with a reference white you choose.",
};

function changeWhite(event: Event) {
  const input = event.target as HTMLInputElement;
  capturePreferences.setWhite(input.valueAsNumber);
  input.value = String(current.whiteNits);
}
</script>

<template>
  <div class="flex flex-col gap-2">
    <h3 class="font-semibold">
      Capture colour
      <span class="badge badge-outline badge-sm">Experimental</span>
    </h3>
    <p class="text-sm opacity-75">
      Windows HDR capture is optional. Applies to Watch, Auto scan and Diagnostics on the next capture.
      Never changes Windows or game settings.
    </p>
    <fieldset
      class="flex flex-wrap gap-2"
      aria-describedby="capture-colour-detail"
    >
      <legend class="sr-only">
        Capture colour mode
      </legend>
      <label
        v-for="mode in modes"
        :key="mode.value"
        class="flex min-w-max flex-1 cursor-pointer items-center gap-2.5 rounded-sm border px-3 py-2 text-sm"
        :class="current.mode === mode.value ? 'border-primary bg-primary/10' : 'border-base-300'"
      >
        <input
          type="radio"
          name="capture-colour"
          class="radio radio-xs radio-primary shrink-0"
          :checked="current.mode === mode.value"
          @change="capturePreferences.setMode(mode.value)"
        >
        <strong>{{ mode.label }}</strong>
      </label>
    </fieldset>
    <p
      id="capture-colour-detail"
      class="text-xs opacity-75"
    >
      {{ details[current.mode] }}
    </p>

    <div
      v-if="current.mode !== 'sdr'"
      class="flex flex-col gap-2 border-t border-base-300 pt-2"
    >
      <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
        <fieldset
          v-if="current.mode === 'auto'"
          class="flex flex-wrap items-center gap-x-4 gap-y-2 text-sm"
          aria-describedby="auto-white-detail"
        >
          <legend class="sr-only">
            HDR reference white source
          </legend>
          <span
            aria-hidden="true"
            class="font-semibold"
          >HDR reference white</span>
          <label class="flex cursor-pointer items-center gap-2">
            <input
              type="radio"
              name="auto-hdr-white"
              class="radio radio-xs radio-primary shrink-0"
              :checked="current.autoWhiteSource === 'system'"
              @change="capturePreferences.setAutoWhiteSource('system')"
            >
            Windows (default)
          </label>
          <label class="flex cursor-pointer items-center gap-2">
            <input
              type="radio"
              name="auto-hdr-white"
              class="radio radio-xs radio-primary shrink-0"
              :checked="current.autoWhiteSource === 'custom'"
              @change="capturePreferences.setAutoWhiteSource('custom')"
            >
            Custom
          </label>
        </fieldset>
        <label
          v-if="current.mode === 'hdr' || current.autoWhiteSource === 'custom'"
          class="flex items-center gap-2 text-sm"
        >
          <span :class="current.mode === 'auto' ? 'sr-only' : 'font-semibold'">HDR reference white</span>
          <input
            type="number"
            class="input input-sm w-20 tabular-nums"
            :min="MIN_HDR_WHITE_NITS"
            :max="MAX_HDR_WHITE_NITS"
            step="1"
            aria-describedby="custom-white-detail"
            :value="current.whiteNits"
            @change="changeWhite"
          >
          <span>nits</span>
        </label>
      </div>
      <p
        v-if="current.mode === 'auto'"
        id="auto-white-detail"
        class="text-xs opacity-75"
      >
        Reference white applies only to detected HDR. Restart capture after moving the game to another display or changing HDR.
      </p>
      <p
        v-if="current.mode === 'hdr' || current.autoWhiteSource === 'custom'"
        id="custom-white-detail"
        class="text-xs opacity-75"
      >
        {{ MIN_HDR_WHITE_NITS }}–{{ MAX_HDR_WHITE_NITS }} nits: normalization, not peak brightness. If OCR misreads text, adjust and rerun Diagnostics.
      </p>
      <p
        v-else
        class="text-xs opacity-75"
      >
        If OCR misreads text, try a custom reference white.
      </p>
      <div
        v-if="current.mode === 'auto'"
        class="flex flex-wrap items-center justify-between gap-2"
      >
        <p class="text-xs opacity-75">
          {{ current.confirmedAutoWhite === null
            ? "HDR will need confirmation before the first scan."
            : `HDR confirmed at ${current.confirmedAutoWhite} nits. Changing the reference or its source asks again.` }}
        </p>
        <button
          v-if="current.confirmedAutoWhite !== null"
          type="button"
          class="btn btn-xs btn-outline"
          @click="capturePreferences.rememberAuto(null)"
        >
          Ask again next time
        </button>
      </div>
    </div>
  </div>
</template>
