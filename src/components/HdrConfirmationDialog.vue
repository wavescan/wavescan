<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from "vue";
import { pendingHdrWhite, resolveHdrConfirmation } from "@/settings/captureStart";

const dialog = ref<HTMLDialogElement | null>(null);

watch(pendingHdrWhite, (white) => {
  const element = dialog.value;
  if (white === null) {
    if (element?.open) element.close();
    return;
  }
  try {
    if (!element) throw new Error("HDR confirmation dialog is unavailable.");
    if (!element.open) element.showModal();
  } catch {
    resolveHdrConfirmation("cancel");
  }
}, { flush: "post" });

onBeforeUnmount(() => resolveHdrConfirmation("cancel"));
</script>

<template>
  <dialog
    ref="dialog"
    class="modal"
    aria-labelledby="hdr-confirm-title"
    aria-describedby="hdr-confirm-description"
    @cancel.prevent="resolveHdrConfirmation('cancel')"
  >
    <div class="modal-box flex flex-col gap-3">
      <h2
        id="hdr-confirm-title"
        class="font-title text-2xl"
      >
        Is HDR enabled?
      </h2>
      <p
        id="hdr-confirm-description"
        class="text-sm"
      >
        Windows reports HDR on the display containing the game. Wavescan will use {{ pendingHdrWhite }} nits for normalization.
        Is that correct? Wavescan can remember your choice on this PC.
      </p>
      <p class="text-sm opacity-75">
        HDR capture is experimental. If OCR misreads text, try a custom reference white in Settings.
        Choosing SDR remembers that mode instead; it does not turn off HDR in Windows or the game.
      </p>
      <div class="modal-action flex-wrap">
        <button
          type="button"
          class="btn btn-ghost"
          @click="resolveHdrConfirmation('cancel')"
        >
          Cancel
        </button>
        <button
          type="button"
          class="btn btn-outline"
          @click="resolveHdrConfirmation('sdr')"
        >
          No, use SDR
        </button>
        <button
          type="button"
          class="btn btn-primary"
          @click="resolveHdrConfirmation('hdr')"
        >
          Yes, use HDR
        </button>
      </div>
    </div>
  </dialog>
</template>
