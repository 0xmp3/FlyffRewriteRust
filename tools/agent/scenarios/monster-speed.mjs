// The monster speed model by version (flyff_rules::early::halves_monster_speed / chase_speed_factor), through the real
// client: a monster spawned next to the character is timed while it strolls, chases the character and walks home.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario monster-speed [--monster MI_AIBATT1] [--speed 0.075] [--version 6]
//
// `--speed` is the monster's propMover fSpeed (metres per 1/60 s frame; Aibatt 0.075). Expected, per frame:
//   before v9 (v6): stroll = chase = return = fSpeed (no halving, no factor);
//   from v9 (V15):  stroll = fSpeed / 2, chase = fSpeed, return = fSpeed / 2 x 2.66.
// Speeds are measured from the client's copy of the monster (the sim positions the server's moves drive), as the
// median of the 100 ms steps in which it moved. The stroll and the way home tell the versions apart; the chase is
// the same in both. Result: { verdict, expected, measured, problems, notes }.
export default async function (h, { flags = {} }) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...words) => {
    await h.gm({ pos: words.map(String) });
    await sleep(400);
  };
  const monster = flags.monster ?? 'MI_AIBATT1';
  const fSpeed = Number(flags.speed ?? 0.075);
  const version = Number(flags.version ?? 6);
  const early = version < 9;
  const expected = early
    ? { stroll: fSpeed, chase: fSpeed, ret: fSpeed }
    : { stroll: fSpeed / 2, chase: fSpeed, ret: (fSpeed / 2) * 2.66 };
  const problems = [];
  const trace = [];
  const notes0 = [];

  const pos = (id) =>
    ev((id) => {
      const d = window.__flyffDebug;
      const e = d.entities().find((x) => x.objId === id);
      return { m: e ? e.pos : null, me: d.self()?.pos ?? null, hp: e?.hp?.[0] ?? 0 };
    }, id);
  /** Samples `id` every 100 ms for `ms`; returns the per-frame speeds of the steps in which it moved (xz) and the
   * distances to the character at the start and the end. */
  const sample = async (id, ms, during) => {
    const steps = [];
    let prev = await pos(id);
    let t0 = Date.now();
    const d0 = prev.m && prev.me ? Math.hypot(prev.m[0] - prev.me[0], prev.m[2] - prev.me[2]) : null;
    const end = t0 + ms;
    const task = during ? during() : null;
    while (Date.now() < end) {
      await sleep(100);
      const cur = await pos(id);
      const t1 = Date.now();
      if (!cur.m || !prev.m) break;
      const dist = Math.hypot(cur.m[0] - prev.m[0], cur.m[2] - prev.m[2]);
      const frames = ((t1 - t0) / 1000) * 60;
      if (dist > 0.02) steps.push(dist / frames);
      if (flags.trace) trace.push([t1 % 100000, Math.round((dist / frames) * 10000) / 10000, cur.me ? Math.round(Math.hypot(cur.m[0] - cur.me[0], cur.m[2] - cur.me[2]) * 10) / 10 : null]);
      prev = cur;
      t0 = t1;
    }
    if (task) await task;
    const d1 = prev.m && prev.me ? Math.hypot(prev.m[0] - prev.me[0], prev.m[2] - prev.me[2]) : null;
    return { steps, d0, d1 };
  };
  const median = (a) => {
    if (a.length === 0) return null;
    const s = [...a].sort((x, y) => x - y);
    return s[Math.floor(s.length / 2)];
  };
  const r4 = (v) => (v === null ? null : Math.round(v * 10000) / 10000);
  const check = (what, got, want) => {
    if (got === null) problems.push(`${what}: no movement measured`);
    else if (Math.abs(got - want) / want > 0.12) problems.push(`${what}: ${r4(got)} per frame, expected ${r4(want)}`);
  };

  await h.login();
  await gm('heal');
  await gm('stat', 'sta', 400);
  await gm('stat', 'str', 1); // a blow or two must not kill it

  // the monster, spawned next to the character
  const before = new Set((await h.near({ flags: { kind: 'monster', n: 200 } })).map((e) => e.id));
  await gm('cn', monster, 1, 0);
  await sleep(1200);
  const mon = (await h.near({ flags: { kind: 'monster', n: 200 } })).find((e) => !before.has(e.id));
  if (!mon) return { verdict: 'FAIL', problems: [`no ${monster} spawned`] };

  const home = await h.adminObject(mon.id);

  // 1. the stroll (IDLE MoveToRandom): long enough for a few walks
  const stroll = await sample(mon.id, 25_000);
  const strollSpeed = median(stroll.steps);
  check('stroll', strollSpeed, expected.stroll);

  // 2. the chase: hit it once (STR 1), then step away
  await gm('heal');
  try {
    await h.pick({ pos: [mon.id], flags: { attack: true } });
  } catch (e) {
    notes0.push(`attack: ${e.message}`);
  }
  await sleep(1500);
  await h.page.keyboard.press('Escape');
  // the character steps 15 m away (a teleport: walking away in attack mode is unreliable); the monster runs after it
  const at = await ev(() => window.__flyffDebug.self()?.pos ?? null);
  await gm('teleport', 1, Math.round(at[0] - Number(flags.dir ?? -1) * 15), Math.round(at[2]));
  trace.length = 0;
  const chase = await sample(mon.id, 3_000);
  const chaseTrace = [...trace];
  const chaseSpeed = median(chase.steps.slice(2, -2)); // past the start, before the arrival
  // the chase is the same in every version (v9's half speed x 2.0); the client catches up after the teleport, and
  // the click does not always engage, so it is reported but only a clear deviation counts
  const notes = [...notes0];
  if (chase.steps.length < 5) notes.push('chase: the monster did not chase (the click did not engage it)');
  else if (Math.abs(chaseSpeed - expected.chase) / expected.chase > 0.3) check('chase', chaseSpeed, expected.chase);

  // 3. the way home. Before v9 a roaming monster that gives up stops where it is and walks home at its next stroll
  // once it is more than 30 m from its spawn point (from v9 it walks home at once, factor 2.66). The character
  // teleports 20 m further away every 4.5 s (a monster nobody sees stops thinking, so it must stay in view) to draw
  // the monster away until it gives up (20 s without landing a blow), then teleports back halfway between it and its spawn point:
  // the monster comes home in view, timed from the client's copy (only the steps that bring it closer to home).
  const start = await ev(() => window.__flyffDebug.self()?.pos ?? null);
  const dir = Number(flags.dir ?? -1); // west by default (Flaris' east edge is near x 7444)
  for (let k = 1; k <= 5; k++) {
    await gm('teleport', 1, Math.round(start[0] + dir * 20 * k), Math.round(start[2]));
    await sleep(4_500);
  }
  const away = await h.adminObject(mon.id).catch(() => null);
  // halfway between the monster and its home: it stays in view all the way back
  const mid = away ? [(away.x + home.x) / 2, (away.z + home.z) / 2] : [home.x - dir * 8, home.z];
  await gm('teleport', 1, Math.round(mid[0]), Math.round(mid[1] + 3));
  await sleep(800);
  const toHome = (p) => Math.hypot(p[0] - home.x, p[2] - home.z);
  const homeSteps = [];
  {
    let prev = (await pos(mon.id)).m;
    let t0 = Date.now();
    const end = t0 + 20_000;
    while (Date.now() < end && prev) {
      await sleep(100);
      const cur = (await pos(mon.id)).m;
      const t1 = Date.now();
      if (!cur) break;
      const closer = toHome(prev) - toHome(cur);
      const dist = Math.hypot(cur[0] - prev[0], cur[2] - prev[2]);
      if (closer > 0.02 && dist < 5) homeSteps.push(dist / (((t1 - t0) / 1000) * 60));
      prev = cur;
      t0 = t1;
    }
  }
  const retSpeed = median(homeSteps.slice(2, -2));
  const ret = { steps: homeSteps.length, awayFromHome: away ? Math.round(Math.hypot(away.x - home.x, away.z - home.z) * 10) / 10 : null };
  check('return', retSpeed, expected.ret);

  return {
    verdict: problems.length ? 'FAIL' : 'PASS',
    monster,
    version,
    expected: { stroll: r4(expected.stroll), chase: r4(expected.chase), ret: r4(expected.ret) },
    measured: {
      stroll: r4(strollSpeed),
      strollSteps: stroll.steps.length,
      chase: r4(chaseSpeed),
      chaseSteps: chase.steps.length,
      ret: r4(retSpeed),
      retSteps: ret.steps,
      awayFromHome: ret.awayFromHome,
      chaseDistance: [chase.d0, chase.d1].map((v) => (v === null ? null : Math.round(v * 10) / 10)),
    },
    problems,
    notes,
    ...(flags.trace ? { chaseTrace } : {}),
  };
}
