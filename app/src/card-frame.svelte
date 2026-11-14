<script lang="ts">
import { onDestroy } from "svelte";
import { type CardFrameDom, cardFrameSwapCreate } from "./card-frame-swap";
import type { ReviewFrame } from "./review-screen";

// The card frame: each document in an `<iframe sandbox="">` of its own (no scripts, no same origin, so the card's HTML cannot reach the page or the Tauri bridge), its document set through the `srcdoc` property and its load listener in place before it is put in, so the only load event is that document's; it fires once the frame's images have loaded. Which frame is on show, and when a document is reported on show, is `card-frame-swap.ts`'s to decide; this component gives it the page.
let { frame, eventTime, onLoaded }: { frame: ReviewFrame; eventTime: (timeStamp: number) => number; onLoaded: (generation: number, timeMs: number) => void } = $props();

let host: HTMLDivElement;

/** The page for the swap; it puts frames in only from the effect below, once `host` is bound. */
function dom(): CardFrameDom<HTMLIFrameElement> {
  const listeners = new Map<HTMLIFrameElement, () => void>();
  return {
    insert(html, hidden, loaded) {
      const element = document.createElement("iframe");
      element.setAttribute("sandbox", "");
      element.title = "card";
      element.className = "card-frame";
      if (hidden) {
        // Out of reach while it loads: no focus, no pointer, not read out.
        element.classList.add("card-frame-pending");
        element.inert = true;
        element.tabIndex = -1;
        element.setAttribute("aria-hidden", "true");
      }
      listeners.set(element, loaded);
      element.addEventListener("load", loaded);
      element.srcdoc = html;
      host.append(element);
      return element;
    },
    reveal(element) {
      element.classList.remove("card-frame-pending");
      element.inert = false;
      element.removeAttribute("tabindex");
      element.removeAttribute("aria-hidden");
    },
    remove(element) {
      const loaded = listeners.get(element);
      if (loaded !== undefined) {
        element.removeEventListener("load", loaded);
        listeners.delete(element);
      }
      element.remove();
    },
    frameNext(run) {
      const id = requestAnimationFrame(run);
      return () => cancelAnimationFrame(id);
    },
  };
}

const swap = cardFrameSwapCreate(dom(), (generation, timeStamp) => onLoaded(generation, eventTime(timeStamp)));
onDestroy(() => swap.destroy());

// Runs whenever the view renders the frame anew, which it does for a guess mark or a busy flag too; the swap ignores a document it already has.
$effect(() => {
  swap.show(frame);
});
</script>

<div class="host" data-card-host bind:this={host}></div>

<style>
  .host {
    flex: 1;
    position: relative;
    isolation: isolate;
    min-height: 0;
  }
  /* The frames fill the same box, so a document loading beneath is laid out as it will be shown. It is covered rather than hidden from rendering, so that it is painted (and its images decoded) before it goes on show. */
  .host :global(.card-frame) {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    border: none;
    background: #ffffff;
    z-index: 1;
  }
  .host :global(.card-frame-pending) {
    z-index: 0;
  }
</style>
