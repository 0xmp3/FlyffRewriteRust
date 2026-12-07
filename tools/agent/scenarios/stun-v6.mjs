// The stun in the client (session 43, item 4 of HANDOFF): `SetStun{ms}` puts the mover's copy into the stun state (`OBJMSG_STUN`:
// the groggy motion, no action) with `CHS_STUN` on its DST copy, as the original client (`CDPClient::OnSetStun` -> `SetStun`);
// `SetStun{0}` takes the flag off and the sim leaves the state. Before, neither client handled the message: a stunned player
// walked on its screen and was pulled back when the stun ended. A Bang (19) stuns: VSixTest stands among them without undying
// (a GM in undying mode is immune), waits for the stun, takes a shot, tries to walk (`forceInput`), and waits for its end.
// v6 profile, VSixTest only.
const BANGS = [7566, 4141];
const OBJSTA_STUN = 0x4000_0000;
const UP = 1; // the forward input bit (Plan/31 section 17.5)

export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? "ok" : "FAIL"}: ${what}`);
  };
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(600);
  };
  const self = () => h.page.evaluate(() => window.__flyffDebug.self());

  await h.login();
  if ((await self()).name !== "VSixTest") throw new Error("VSixTest only");
  await gm("noundying");
  await gm("teleport", 1, ...BANGS);
  await sleep(3000);
  // the control: the same input walks when not stunned
  {
    const from = (await self()).pos;
    await h.page.evaluate(
      (b) => window.__flyffDebug.test.forceInput(b, 600),
      UP,
    );
    await sleep(700);
    const to = (await self()).pos;
    const moved = Math.hypot(to[0] - from[0], to[2] - from[2]);
    log(`moved ${moved.toFixed(2)} m when not stunned`);
    check(moved > 1, "the forward input walks when not stunned");
  }
  // polled in the page (a stun of a Bang lasts about two seconds)
  const stunned = await h.page.evaluate(
    async ({ bit, ms }) => {
      const until = Date.now() + ms;
      while (Date.now() < until) {
        const s = window.__flyffDebug.self();
        if ((s.state & bit) !== 0) return s;
        await new Promise((r) => setTimeout(r, 50));
      }
      return null;
    },
    { bit: OBJSTA_STUN, ms: 120000 },
  );
  check(
    stunned !== null,
    "a Bang stunned VSixTest and the own copy is in the stun state",
  );
  if (stunned) {
    await h.shot({ pos: ["stun-v6-groggy"] });
    // walking while stunned: the own copy stays where it is (before: it walked off and was pulled back)
    const from = (await self()).pos;
    await h.page.evaluate(
      (b) => window.__flyffDebug.test.forceInput(b, 600),
      UP,
    );
    await sleep(700);
    const s = await self();
    const moved = Math.hypot(s.pos[0] - from[0], s.pos[2] - from[2]);
    log(
      `moved ${moved.toFixed(2)} m while stunned (state ${s.state.toString(16)})`,
    );
    check(
      (s.state & OBJSTA_STUN) === 0 || moved < 0.3,
      "no step while stunned",
    );
    // the end: the own copy leaves the stun state
    const ended = await h.page.evaluate(
      async ({ bit, ms }) => {
        const until = Date.now() + ms;
        while (Date.now() < until) {
          if ((window.__flyffDebug.self().state & bit) === 0) return true;
          await new Promise((r) => setTimeout(r, 50));
        }
        return false;
      },
      { bit: OBJSTA_STUN, ms: 30000 },
    );
    check(ended, "the stun ends on the own copy");
  }
  await gm("undying");
  await h.relog();
  if (problems.length) throw new Error(problems.join("; "));
}
