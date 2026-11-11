<script lang="ts">
import type { ReviewFrame } from "./review-screen";

// The card frame: an `<iframe sandbox="">` (no scripts, no same origin, so the card's HTML cannot reach the page or the Tauri bridge) whose document is set through the `srcdoc` property. A fresh frame per document, with its load listener in place before it is inserted, so the only load event is that document's; it fires once the frame's images have loaded, and the next animation frame's time is when the card is on screen.
let { frame, eventTime, onLoaded }: { frame: ReviewFrame; eventTime: (timeStamp: number) => number; onLoaded: (generation: number, timeMs: number) => void } = $props();

let host: HTMLDivElement;

$effect(() => {
  const { document: html, generation } = frame;
  const element = document.createElement("iframe");
  element.setAttribute("sandbox", "");
  element.title = "card";
  element.className = "card-frame";
  const loaded = () => {
    requestAnimationFrame((painted) => onLoaded(generation, eventTime(painted)));
  };
  element.addEventListener("load", loaded, { once: true });
  element.srcdoc = html;
  host.replaceChildren(element);
  return () => {
    element.removeEventListener("load", loaded);
  };
});
</script>

<div class="host" bind:this={host}></div>

<style>
  .host {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  .host :global(.card-frame) {
    flex: 1;
    border: none;
    background: #ffffff;
  }
</style>
