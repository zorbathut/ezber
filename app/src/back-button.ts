/** A listener the platform registered: Tauri's `PluginListener` as `onBackButtonPress` gives it. */
export type BackButtonListener = { unregister(): Promise<void> };

/** Registers `handler` for the back key, in the platform's own time. */
export type BackButtonRegister = (handler: () => void) => Promise<BackButtonListener>;

/** Listens to the back key through `register`, calling `onBack` on each press, until the function returned is called. A registration that completes after that is undone at once, so a screen left quickly never keeps the key. Failures go to `onError`: while nothing listens, the key keeps its default (on Android, leaving the app). */
export function backButtonListen(register: BackButtonRegister, onBack: () => void, onError: (error: unknown) => void): () => void {
  let stopped = false;
  let listener: BackButtonListener | undefined;
  const unregister = (done: BackButtonListener) => {
    done.unregister().catch(onError);
  };
  register(onBack)
    .then((registered) => {
      if (stopped) {
        unregister(registered);
      } else {
        listener = registered;
      }
    })
    .catch(onError);
  return () => {
    stopped = true;
    if (listener !== undefined) {
      unregister(listener);
      listener = undefined;
    }
  };
}
