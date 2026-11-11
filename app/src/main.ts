import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { mount } from "svelte";
import "./app.css";
import { appModelCreate } from "./app-model.svelte";
import AppShell from "./app-shell.svelte";
import { ipcCreate } from "./ipc";
import { soundDepsBrowser, soundPlayerCreate } from "./sound-player";

const run = ipcCreate((command, args) => invoke(command, args));
const now = () => Date.now();
const app = appModelCreate({
  run,
  now,
  away: () => !document.hasFocus() || document.visibilityState === "hidden",
  // The moment of an event as Unix ms: now, less how long ago the event was. Its age is measured on the monotonic clock its timeStamp uses; `performance.timeOrigin + timeStamp` would be wrong after a suspend, during which that clock stops while the wall clock does not.
  eventTime: (timeStamp) => Date.now() - Math.max(0, performance.now() - timeStamp),
  timerSet(delayMs, fire) {
    const timer = setTimeout(fire, delayMs);
    return () => clearTimeout(timer);
  },
  soundsCreate: (onError) => soundPlayerCreate(soundDepsBrowser(onError)),
});

// The page's CSP also governs the card frame (a srcdoc frame inherits it); a violation is a bug in the policy or in a card, and goes to the log.
document.addEventListener("securitypolicyviolation", (event) => {
  console.error(`[csp] ${event.violatedDirective} blocked ${event.blockedURI || "(inline)"} in ${event.documentURI}`);
});

const target = document.getElementById("app");
if (target === null) {
  throw new Error("index.html has no #app element");
}
mount(AppShell, { target, props: { app } });

// Closing the window first takes down a card left up, with its focus lapses; the window closes whatever happens.
getCurrentWindow()
  .onCloseRequested(async () => {
    try {
      await app.close();
    } catch (error) {
      console.error("[ezber] taking down the card at close failed", error);
    }
  })
  .catch((error) => console.error("[ezber] cannot watch for the window closing; a card left up will be taken down without its focus lapses", error));

async function start(): Promise<void> {
  await app.start();
  const script = app.model.info?.selfdrive;
  // Compiled in only for development builds, so release assets do not carry the self-drive at all.
  if (__EZBER_SELFDRIVE__ && script !== undefined) {
    const { selfdriveRun } = await import("./selfdrive");
    await selfdriveRun(script, { app, run, now });
  }
}

start().catch((error) => console.error("[ezber] start failed", error));
