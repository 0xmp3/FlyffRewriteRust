// Ours, not upstream's: where the weather comes from, the client side (plan step 2; notes in Documents\Flyff\notes\weather.md).
//
// The server's `[weather] mode` (`<home>/ours.toml`): "game" = upstream's weather (the rain / snow kind its messages carry);
// "ours" = our schedule (`ours-weather`), whose exact weather (overcast, storm: the old messages cannot say these) is read from
// `GET /api/ours/weather`: at start, every POLL_MS, and at once when upstream's weather kind changes (the server announces every
// change with its `Environment` message too). Failing requests keep the last answer; no answer = the game's weather.
//
// No imports beyond types: state.ts (read by wind.ts, imported by the model patch) reads this (import-cycle rule).

import type { WeatherPreset } from './state';

const POLL_MS = 20_000;
const PRESETS: readonly string[] = ['clear', 'overcast', 'rain', 'storm', 'snow'];

interface WeatherDoc {
  readonly mode: 'game' | 'ours';
  readonly weather: WeatherPreset;
  readonly version: number;
}

let doc: WeatherDoc | null = null;
let lastAsk = -Infinity;
let inFlight = false;
let lastKey: string | null = null;
let answers = 0;
/** The weather kind changed while a request was out: its answer may be older than the change, ask again after it. */
let askAgain = false;
/** A request that hangs is given up after this long (polling goes on). */
const TIMEOUT_MS = 8_000;

function ask(): void {
  inFlight = true;
  lastAsk = performance.now();
  fetch('/api/ours/weather', {
    cache: 'no-store',
    credentials: 'same-origin',
    signal: AbortSignal.timeout(TIMEOUT_MS),
  })
    .then(async (res) => {
      if (!res.ok) return;
      const d = (await res.json()) as { mode?: unknown; weather?: unknown; version?: unknown };
      if (
        (d.mode === 'game' || d.mode === 'ours') &&
        typeof d.weather === 'string' &&
        PRESETS.includes(d.weather)
      )
        doc = {
          mode: d.mode,
          weather: d.weather as WeatherPreset,
          version: typeof d.version === 'number' ? d.version : 0,
        };
      answers++;
    })
    .catch(() => {
      // keep the last answer
    })
    .finally(() => {
      inFlight = false;
      if (askAgain) {
        askAgain = false;
        ask();
      }
    });
}

/** Every frame (state.ts): asks when due, or at once when upstream's weather kind `key` changed. */
export function pollWeatherSource(key: string): void {
  const changed = lastKey !== null && key !== lastKey;
  lastKey = key;
  if (inFlight) {
    if (changed) askAgain = true;
    return;
  }
  if (changed || performance.now() - lastAsk >= POLL_MS) ask();
}

/** Our schedule's weather, or `null` when the server runs the game's weather (or has not answered). */
export function sourcePreset(): WeatherPreset | null {
  return doc?.mode === 'ours' ? doc.weather : null;
}

/** Probe. */
export function sourceDebug(): {
  mode: string | null;
  weather: string | null;
  version: number | null;
  answers: number;
} {
  return {
    mode: doc?.mode ?? null,
    weather: doc?.weather ?? null,
    version: doc?.version ?? null,
    answers,
  };
}
