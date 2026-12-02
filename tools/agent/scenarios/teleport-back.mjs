// A player who teleports away and straight back must not keep its old position on the other clients (two players; the setup of
// pk-karma-v6: VSixTest and the partner account `.dev-v6/pk-account.txt`). Per gap between the teleports (ms) it compares what the
// partner's client shows with where VSixTest stands.
//   node tools/agent/harness.mjs scenario teleport-back [--gaps 0,300,700,1500]
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';

const AWAY = [6968, 3328]; // Flaris town
const FIELD = [6778, 3310]; // west of it, out of its view range

export default async function (h, { flags = {} }) {
  const { sleep, log } = h;
  const problems = [];
  const tp = (x, z) => h.gm({ pos: ['teleport', '1', String(x), String(z)] });
  await h.login();
  const main = await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name);
  if (main !== 'VSixTest') throw new Error(`the harness page plays ${main}: VSixTest only`);
  const auth = (a) => execFileSync(join(process.cwd(), 'target', 'debug', 'flyff.exe'), ['--home', join(process.cwd(), '.dev-v6'), 'account', 'set-auth', 'pkvictim', a]);
  auth('admin'); // only to place the partner
  await h.closeSecond();
  await h.second({ file: 'pk-account.txt', name: flags.partner ?? 'PkVictim' });
  await h.as2(() => tp(...FIELD));
  await sleep(2500);
  auth('player');
  const p = await h.as2(() => h.page.evaluate(() => window.__flyffDebug.self().pos));
  const seen = () =>
    h.as2(() =>
      h.page.evaluate((n) => window.__flyffDebug.entities('player').find((e) => e.name === n)?.pos ?? null, main),
    );
  const home = [Math.round(p[0]) - 2, Math.round(p[2])];
  // how often the partner's page draws (a background page may hardly draw: several batches then come in one drain)
  const fps = await h.as2(() =>
    h.page.evaluate(
      () =>
        new Promise((ok) => {
          let n = 0;
          const f = () => {
            n += 1;
            requestAnimationFrame(f);
          };
          requestAnimationFrame(f);
          setTimeout(() => ok(n), 2000);
        }),
    ),
  );
  log('partner frames in 2 s', fps);
  for (const gap of String(flags.gaps ?? '0,300,700,1500').split(',').map(Number)) {
    await tp(...home);
    await sleep(6000);
    await tp(...AWAY);
    await sleep(gap);
    const away = await seen();
    await tp(...home);
    await sleep(3000);
    const at = await seen();
    const ok = at !== null && Math.hypot(at[0] - home[0], at[2] - home[1]) < 3;
    log(`${ok ? 'ok' : 'FAIL'}: gap ${gap} ms: away ${JSON.stringify(away)}, back ${JSON.stringify(at)}, real ${home}`);
    if (!ok) problems.push(gap);
  }
  await h.closeSecond();
  return { verdict: problems.length === 0 ? 'pass' : 'problems', problems };
}
