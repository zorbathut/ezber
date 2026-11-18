import type { MediaSound } from "./generated/ipc";

/**
 * Plays a card side's sounds, in order. The page plays them, not the card frame: the frame runs no scripts (so its controls would be inert), and WebKitGTK does not play `<audio>` from a custom scheme. So each sound is fetched from the media scheme, turned into a `blob:` URL and played from there.
 */
export type SoundPlayer = {
  /** Stops anything playing and plays `sounds`, one after another. */
  play(sounds: readonly MediaSound[]): void;
  stop(): void;
};

export type SoundDeps = {
  /** The sound's bytes; undefined when the media scheme has no file for it (HTTP 404). */
  fetchBlob(url: string): Promise<Blob | undefined>;
  urlCreate(blob: Blob): string;
  urlRevoke(url: string): void;
  /** Plays a URL; resolves when it has ended or `signal` aborts it. */
  audioPlay(url: string, signal: AbortSignal): Promise<void>;
  onError(error: unknown): void;
};

export function soundPlayerCreate(deps: SoundDeps): SoundPlayer {
  let current: AbortController | undefined;

  async function sequence(sounds: readonly MediaSound[], signal: AbortSignal): Promise<void> {
    for (const sound of sounds) {
      if (signal.aborted) {
        return;
      }
      let blob: Blob | undefined;
      try {
        blob = await deps.fetchBlob(sound.url);
      } catch (error) {
        deps.onError(new Error(`the sound ${sound.name} cannot be loaded: ${error instanceof Error ? error.message : String(error)}`, { cause: error }));
        continue;
      }
      if (signal.aborted) {
        return;
      }
      if (blob === undefined) {
        // Expected on a device that took the import in by sync and has not fetched this file yet: the card plays without it until it arrives.
        continue;
      }
      const url = deps.urlCreate(blob);
      try {
        await deps.audioPlay(url, signal);
      } catch (error) {
        deps.onError(new Error(`the sound ${sound.name} cannot be played: ${error instanceof Error ? error.message : String(error)}`, { cause: error }));
      } finally {
        deps.urlRevoke(url);
      }
    }
  }

  return {
    play(sounds) {
      current?.abort();
      const controller = new AbortController();
      current = controller;
      sequence(sounds, controller.signal).catch(deps.onError);
    },
    stop() {
      current?.abort();
      current = undefined;
    },
  };
}

/** The real media for `soundPlayerCreate`. */
export function soundDepsBrowser(onError: (error: unknown) => void): SoundDeps {
  return {
    async fetchBlob(url) {
      const response = await fetch(url);
      if (response.status === 404) {
        return undefined;
      }
      if (!response.ok) {
        throw new Error(`${url}: HTTP ${response.status}`);
      }
      return response.blob();
    },
    urlCreate: (blob) => URL.createObjectURL(blob),
    urlRevoke: (url) => URL.revokeObjectURL(url),
    audioPlay(url, signal) {
      return new Promise<void>((resolve, reject) => {
        const audio = new Audio(url);
        signal.addEventListener(
          "abort",
          () => {
            audio.pause();
            resolve();
          },
          { once: true },
        );
        audio.addEventListener("ended", () => resolve(), { once: true });
        audio.addEventListener("error", () => reject(new Error(audio.error?.message || `media error ${audio.error?.code ?? "unknown"}`)), { once: true });
        audio.play().catch(reject);
      });
    },
    onError,
  };
}
