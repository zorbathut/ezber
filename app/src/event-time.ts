/**
 * The moment of a DOM event as whole Unix ms: `nowMs` (the wall clock now), less how long ago the event was. Its age is measured on the monotonic clock its `timeStamp` uses, read now as `monotonicNowMs`; `performance.timeOrigin + timeStamp` would be wrong after a suspend, during which that clock stops while the wall clock does not.
 *
 * Rounded, as the commands take whole milliseconds and Chromium's WebView (Android) gives sub-millisecond `timeStamp`s.
 */
export function eventTime(timeStamp: number, nowMs: number, monotonicNowMs: number): number {
  return Math.round(nowMs - Math.max(0, monotonicNowMs - timeStamp));
}
