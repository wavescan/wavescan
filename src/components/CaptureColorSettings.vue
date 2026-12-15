<script setup lang="ts">
import type { CaptureColorMode } from "@/ipc/types";
import { capturePreferences } from "@/settings/captureColor";

const current = capturePreferences.current;
const modes: { value: CaptureColorMode; label: string; detail: string }[] = [
  { value: "sdr", label: "SDR (default)", detail: "The original capture path. Turn off HDR in the game." },
  { value: "auto", label: "Automatic (Windows)", detail: "Detect the game window's display colour and confirm HDR before scanning." },
  { value: "hdr", label: "HDR (manual)", detail: "Use HDR capture with a reference white you choose." },
];

function changeWhite(event: Event) {
  const input = event.target as HTMLInputElement;
  capturePreferences.setWhite(input.valueAsNumber);
  input.value = String(current.whiteNits);
}
</script>

<template>
  <div class="flex flex-col gap-3">
    <h3 class="font-semibold">
      Capture colour
      <span class="badge badge-outline badge-sm">Experimental</span>
    </h3>
    <p class="text-sm opacity-75">
      Windows HDR capture is optional. This affects Watch mode, Auto mode and Diagnostics on the next capture.
      It never changes Windows or game settings.
    </p>
    <fieldset class="flex flex-col gap-2">
      <legend class="sr-only">
        Capture colour mode
      </legend>
      <label
        v-for="mode in modes"
        :key="mode.value"
        class="flex cursor-pointer items-start gap-3 rounded-sm border p-3 text-sm"
        :class="current.mode === mode.value ? 'border-primary bg-primary/10' : 'border-base-300'"
      >
        <input
          type="radio"
          name="capture-colour"
          class="radio radio-sm radio-primary mt-1"
          :checked="current.mode === mode.value"
          @change="capturePreferences.setMode(mode.value)"
        >
        <span class="flex flex-col">
          <strong>{{ mode.label }}</strong>
          <span class="opacity-75">{{ mode.detail }}</span>
        </span>
      </label>
    </fieldset>
    <template v-if="current.mode === 'hdr'">
      <label class="flex flex-wrap items-center gap-3 text-sm">
        HDR reference white (nits)
        <input
          type="number"
          class="input input-sm w-28"
          min="80"
          max="400"
          step="1"
          :value="current.whiteNits"
          @change="changeWhite"
        >
      </label>
      <p class="text-xs opacity-75">
        80–400 nits. This is the normalization reference, not the display's peak brightness.
        If text is misread, adjust it and run Diagnostics again.
      </p>
    </template>
    <template v-if="current.mode === 'auto'">
      <p class="text-xs opacity-75">
        {{ current.confirmedAutoWhite === null
          ? "HDR will need confirmation before the first scan."
          : `HDR confirmed at ${current.confirmedAutoWhite} nits. A changed reference white will need confirmation again.` }}
        Automatic reference white may still need manual calibration. Restart capture if the game moves to another display or HDR changes.
      </p>
      <button
        v-if="current.confirmedAutoWhite !== null"
        type="button"
        class="btn btn-sm btn-outline self-start"
        @click="capturePreferences.rememberAuto(null)"
      >
        Ask again next time
      </button>
    </template>
  </div>
</template>
