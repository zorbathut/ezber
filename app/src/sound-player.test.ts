import { afterEach, describe, expect, it, vi } from "vitest";
import type { MediaSound } from "./generated/ipc";
import { type SoundDeps, soundDepsBrowser, soundPlayerCreate } from "./sound-player";

function sound(name: string): MediaSound {
  return { name, url: `shuharimedia://localhost/${name}` };
}

/** Fake media: every sound "plays" until the test ends it. */
function fakeDeps(failing: readonly string[] = [], absent: readonly string[] = []) {
  const events: string[] = [];
  const errors: unknown[] = [];
  const playing = new Map<string, () => void>();
  let blobs = 0;
  const deps: SoundDeps = {
    async fetchBlob(url) {
      events.push(`fetch ${url}`);
      if (failing.some((name) => url.endsWith(name))) {
        throw new Error(`${url}: HTTP 500`);
      }
      if (absent.some((name) => url.endsWith(name))) {
        return undefined;
      }
      return new Blob([url]);
    },
    urlCreate() {
      blobs += 1;
      return `blob:${blobs}`;
    },
    urlRevoke(url) {
      events.push(`revoke ${url}`);
    },
    audioPlay(url, signal) {
      events.push(`play ${url}`);
      return new Promise<void>((resolve) => {
        playing.set(url, resolve);
        signal.addEventListener("abort", () => {
          events.push(`stop ${url}`);
          resolve();
        });
      });
    },
    onError(error) {
      errors.push(error);
    },
  };
  const end = (url: string) => {
    const resolve = playing.get(url);
    if (resolve === undefined) {
      throw new Error(`${url} is not playing`);
    }
    playing.delete(url);
    resolve();
  };
  return { deps, events, errors, end };
}

async function settle(): Promise<void> {
  for (let i = 0; i < 10; i += 1) {
    await Promise.resolve();
  }
}

describe("the sound player", () => {
  it("fetches each sound from the media scheme and plays them in order, one after another", async () => {
    const { deps, events, errors, end } = fakeDeps();
    const player = soundPlayerCreate(deps);
    player.play([sound("a.mp3"), sound("b.ogg")]);
    await settle();
    expect(events).toEqual(["fetch shuharimedia://localhost/a.mp3", "play blob:1"]);
    end("blob:1");
    await settle();
    expect(events).toEqual(["fetch shuharimedia://localhost/a.mp3", "play blob:1", "revoke blob:1", "fetch shuharimedia://localhost/b.ogg", "play blob:2"]);
    end("blob:2");
    await settle();
    expect(events.at(-1)).toBe("revoke blob:2");
    expect(errors).toEqual([]);
  });

  it("stops what is playing and plays nothing more of it when stopped or given something else", async () => {
    const { deps, events } = fakeDeps();
    const player = soundPlayerCreate(deps);
    player.play([sound("a.mp3"), sound("b.mp3")]);
    await settle();
    player.play([sound("c.mp3")]);
    await settle();
    expect(events).toContain("stop blob:1");
    expect(events.filter((event) => event.startsWith("fetch"))).toEqual(["fetch shuharimedia://localhost/a.mp3", "fetch shuharimedia://localhost/c.mp3"]);
    player.stop();
    await settle();
    expect(events).toContain("stop blob:2");
    expect(events.filter((event) => event.startsWith("fetch"))).toHaveLength(2);
  });

  it("reports a sound that cannot be fetched and goes on with the rest", async () => {
    const { deps, events, errors } = fakeDeps(["gone.mp3"]);
    const player = soundPlayerCreate(deps);
    player.play([sound("gone.mp3"), sound("b.mp3")]);
    await settle();
    expect(errors).toHaveLength(1);
    expect(String(errors[0])).toContain("gone.mp3");
    expect(events.at(-1)).toBe("play blob:1");
  });

  it("passes over a sound whose file has not arrived, without a notice", async () => {
    const { deps, events, errors } = fakeDeps([], ["later.mp3"]);
    const player = soundPlayerCreate(deps);
    player.play([sound("later.mp3"), sound("b.mp3")]);
    await settle();
    expect(errors).toEqual([]);
    expect(events).toEqual(["fetch shuharimedia://localhost/later.mp3", "fetch shuharimedia://localhost/b.mp3", "play blob:1"]);
  });
});

describe("the browser's media for the sound player", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("takes a 404 as a sound not here, and any other failure as an error", async () => {
    const errors: unknown[] = [];
    const deps = soundDepsBrowser((error) => errors.push(error));
    vi.stubGlobal("fetch", async () => new Response(null, { status: 404 }));
    await expect(deps.fetchBlob("shuharimedia://localhost/later.mp3")).resolves.toBeUndefined();
    vi.stubGlobal("fetch", async () => new Response(null, { status: 500 }));
    await expect(deps.fetchBlob("shuharimedia://localhost/broken.mp3")).rejects.toThrow("500");
    vi.stubGlobal("fetch", async () => new Response("sound", { status: 200 }));
    await expect(deps.fetchBlob("shuharimedia://localhost/here.mp3")).resolves.toBeInstanceOf(Blob);
    expect(errors).toEqual([]);
  });
});
