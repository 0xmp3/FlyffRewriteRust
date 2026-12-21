// Ours: a page clock the harness can stop, so two pictures of the same view can be compared pixel by pixel.
//
// The client reads `performance.now()`, `Date.now()` and the time `requestAnimationFrame` hands over. `CLOCK_INIT` runs before any of the
// page's own code and wraps all three. Until `freeze` they pass the real time through. Frozen, the client keeps drawing frames, loading
// and answering the server, but no time passes for it: no monster walks, no water, cloud or effect moves. `thaw` lets time run on from
// where it stood.
//
// The clock never runs backwards: the client's simulation counts 60 Hz frames from it, and a clock that went back stalls the sim until
// the real time caught up (2026-12-21: the character stopped following the server's teleports). So `freeze(ms)` only moves forward (a
// jump ahead looks like a tab that was hidden, which the client handles), and `thaw` lets it run on from where it stood: from then on it
// is ahead of the real clock by a jump it was given, or behind by the time it stood still (harmless: it only has to run forward).
//
// `Math.random` becomes a seeded sequence when `seed` is called (eye blinks, particle jitter). Not before a login: the client draws ids from
// it, and the same sequence in a second visit left upstream's client on its loading screen (2026-12-21).

/** Runs in the page (Playwright `addInitScript`). */
export const CLOCK_INIT = () => {
  const realNow = performance.now.bind(performance);
  const realDate = Date.now.bind(Date);
  const realRaf = window.requestAnimationFrame.bind(window);
  /** What the page's clock is ahead of the real one (ms), once it was frozen at a later time. */
  let lead = 0;
  let dateLead = 0;
  let frozen = null;
  let frozenDate = 0;
  const now = () => frozen ?? realNow() + lead;
  performance.now = now;
  Date.now = () => (frozen === null ? realDate() + dateLead : frozenDate);
  window.requestAnimationFrame = (cb) => realRaf((t) => cb(frozen ?? t + lead));
  window.__oursClock = {
    /** Stops the clock at `ms` (default: now; never earlier than now). Returns the time it stands at. */
    freeze(ms, date) {
      const t = now();
      frozen = ms === undefined || ms === null ? t : Math.max(t, ms);
      frozenDate = date ?? Date.now();
      return frozen;
    },
    /** Moves the stopped clock on. */
    step(ms) {
      if (frozen === null) return null;
      frozen += Math.max(0, ms);
      frozenDate += Math.max(0, ms);
      return frozen;
    },
    /** Lets the clock run on from where it stood. */
    thaw() {
      if (frozen === null) return;
      lead = frozen - realNow();
      dateLead = frozenDate - realDate();
      frozen = null;
    },
    frozen: () => frozen,
    now,
    /** Seeds `Math.random` (mulberry32). */
    seed(s) {
      let a = s >>> 0;
      Math.random = () => {
        a = (a + 0x6d2b79f5) >>> 0;
        let t = a;
        t = Math.imul(t ^ (t >>> 15), t | 1);
        t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
      };
    },
  };
};
