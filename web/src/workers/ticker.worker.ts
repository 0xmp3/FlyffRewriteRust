// The timer of the hidden-tab pump (`game/background.ts`): browsers slow the timers of a hidden page to one per second, after minutes to one per
// minute, but not those of its workers. The message is the interval in ms; each tick posts back.

const scope = self as unknown as {
  onmessage: ((e: MessageEvent<number>) => void) | null;
  postMessage(m: 0): void;
};
let timer: ReturnType<typeof setInterval> | undefined;

scope.onmessage = (e) => {
  clearInterval(timer);
  timer = setInterval(() => {
    scope.postMessage(0);
  }, e.data);
};
