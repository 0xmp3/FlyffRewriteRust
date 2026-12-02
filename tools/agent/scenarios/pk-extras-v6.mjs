// The extras of the karma PK system of the v6 profile (before v8; server combat/pvp/karma.rs, client features/pvp/pkEnemies) with two
// players: the harness account (VSixTest) and the partner account (PkVictim, `.dev-v6/pk-account.txt`; see pk-karma-v6).
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario pk-extras-v6
//
//   1. the partner (karma 5000, so it stays a "normal" player) hits VSixTest with Ctrl: a PK session on both clients, the PK flag, and
//      VSixTest may hit back without Ctrl (before the hit it may not) at no karma cost;
//   2. "automatic P.K" of the options window (FREEPK_MODE): an innocent may be attacked without Ctrl while it is on;
//   3. a connection that just drops outside a safety zone: the character stays about 10 s, then goes, and the session ends;
//   4. a duel outside the towns: the request, the fight, no karma, a result (fame);
//      then a duel lost by leaving the zone: for 10 s no first strike on an innocent;
//   5. a kill 80+ levels apart: fame +1 for the killer, 1 % less for the victim, no session left;
//   6. the Scroll of Forgiveness: one karma grade up for a chaotic, refused (and kept) for a normal player;
//   7. the partner's Logout outside a safety zone: refused in combat, else the 10 s countdown.
// Result: { verdict, steps, problems }.
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';

const FIELD = [6700, 3300]; // west of Flaris town: Madrigal's default zone, penalty PK
const SCROLL_FORGIVE = 10427; // II_SYS_SYS_SCR_FORGIVE
const FREEPK_MODE = 0x1000;

export default async function (h, { flags = {} }) {
  const { sleep, log } = h;
  const problems = [];
  const steps = {};
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
    return ok;
  };
  const repo = process.cwd();
  const home = join(repo, '.dev-v6');
  const cli = (...args) => execFileSync(join(repo, 'target', 'debug', 'flyff.exe'), ['--home', home, ...args]).toString();
  const gm = async (...words) => {
    await h.gm({ pos: words.map(String) });
    await sleep(600);
  };
  const me = () =>
    h.page.evaluate(() => {
      const d = window.__flyffDebug;
      const s = d.agent.store('self');
      return {
        name: s.name, karma: s.pk.karma, fame: s.fame, dead: s.dead, hp: s.hp, level: s.level, mode: s.modeFlags,
        world: d.agent.store('world')?.worldId ?? null, enemies: d.features.pkEnemies(),
      };
    });
  const idOf = (name) =>
    h.page.evaluate((n) => window.__flyffDebug.entities('player').find((x) => x.name === n)?.objId ?? null, name);
  /** The client's attack gate for the player `name` right now (0 no, 2 a PK target). */
  const gate = async (name) => {
    const id = await idOf(name);
    return id === null ? null : h.page.evaluate((i) => window.__flyffDebug.features.attackable(i).code, id);
  };
  const attack = async (name, { ctrl, holdMs = 1500, tries = 12 }) => {
    const id = await idOf(name);
    if (id === null) throw new Error(`${name} is not near`);
    if (ctrl) await h.page.keyboard.down('Control');
    try {
      for (let i = 0; ; i++) {
        try {
          await h.pick({ pos: [id], flags: { attack: true } });
          break;
        } catch (e) {
          if (i >= tries) throw e;
          await h.page.keyboard.down('ArrowLeft');
          await sleep(400);
          await h.page.keyboard.up('ArrowLeft');
        }
      }
      if (ctrl) await sleep(holdMs);
    } finally {
      if (ctrl) await h.page.keyboard.up('Control');
    }
  };
  const until = async (fn, ms = 15_000, step = 250) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await fn()) return true;
      await sleep(step);
    }
    return false;
  };
  const stopFight = async () => {
    await h.page.keyboard.press('Escape');
    await h.as2(() => h.page.keyboard.press('Escape'));
  };
  const revive = async () => {
    await h.click({ pos: ['WIDC_REVIVAL_TO_LODESTAR'], flags: { wait: 1500 } });
    await until(async () => !(await me()).dead, 15_000);
    await sleep(1500);
    await h.settle(60_000).catch(() => {});
  };

  const partner = flags.partner ?? 'PkVictim';
  /** Logs the partner in with GM rights, runs `fn`, then logs it in again as a normal player. */
  const asGm2 = async (fn) => {
    cli('account', 'set-auth', 'pkvictim', 'admin');
    await h.closeSecond();
    await h.second({ file: 'pk-account.txt', name: partner });
    await h.as2(fn);
    cli('account', 'set-auth', 'pkvictim', 'player');
    await h.closeSecond();
    await h.second({ file: 'pk-account.txt', name: partner });
  };
  const setup2 = (karma, fame) => async () => {
    await gm('noundying');
    if ((await me()).dead) await revive();
    await gm('level', 'mercenary', 30);
    await gm('stat', 'str', 15);
    await gm('stat', 'sta', 100);
    await gm('PvpParam', fame, karma);
    await gm('addexp', 5000);
    await gm('teleport', 1, FIELD[0] + 2, FIELD[1] + 2);
    await h.settle();
    await gm('heal');
  };

  // ---- setup ---------------------------------------------------------------------------------------------------------
  await h.login();
  const main = (await me()).name;
  if (main !== 'VSixTest') throw new Error(`the harness page plays ${main}; this scenario changes levels and karma: VSixTest only`);
  if ((await me()).dead) await revive();
  await gm('noundying');
  await gm('level', 'mercenary', 30);
  await gm('stat', 'str', 15);
  await gm('stat', 'sta', 200);
  await gm('PvpParam', 10, 0);
  await gm('teleport', 1, FIELD[0], FIELD[1]);
  await h.settle();
  await gm('heal');
  await asGm2(setup2(5000, 200));
  await sleep(1500);

  // ---- 1. the PK session ---------------------------------------------------------------------------------------------
  const before = { gate: await gate(partner), enemies: (await me()).enemies };
  check(before.gate === 0 && before.enemies.length === 0, `an innocent is no target without Ctrl (${JSON.stringify(before)})`);
  await h.as2(() => attack(main, { ctrl: true }));
  const pid = await idOf(partner);
  const started = await until(async () => (await me()).enemies.includes(pid), 8000);
  check(started, 'VSixTest: the PK session with the partner runs');
  const p1 = await h.as2(() => me());
  check(p1.enemies.length === 1, `the partner: the session runs too (${JSON.stringify(p1.enemies)})`);
  check(p1.karma === 4950, `the first hit cost the partner 50 karma, it stays normal (${p1.karma})`);
  const g1 = await gate(partner);
  check(g1 === 2, `VSixTest may hit back without Ctrl (gate ${g1})`);
  const hp2 = (await h.as2(() => me())).hp;
  await attack(partner, { ctrl: false });
  const landed = await until(async () => (await h.as2(() => me())).hp < hp2, 12_000);
  check(landed, 'the hit back lands');
  steps.flagShot = await h.shot({ pos: ['pk-flag'], flags: {} }).catch((e) => String(e.message ?? e));
  check((await me()).karma === 0, `hitting back costs no karma (${(await me()).karma})`);
  await stopFight();

  // ---- 3. a dropped connection outside a safety zone -----------------------------------------------------------------------
  await sleep(6000);
  await h.closeSecond();
  const t0 = Date.now();
  await sleep(4000);
  check((await idOf(partner)) !== null, 'the partner is still there 4 s after its connection dropped');
  await until(async () => (await idOf(partner)) === null, 20_000);
  const gone = Date.now() - t0;
  steps.lingerMs = gone;
  check(gone > 8000 && gone < 14_000, `it leaves after about 10 s (${gone} ms)`);
  check((await me()).enemies.length === 0, 'its logout ended the session');

  // ---- 2. automatic P.K --------------------------------------------------------------------------------------------------
  await h.second({ file: 'pk-account.txt', name: partner });
  await sleep(1500);
  await until(async () => (await idOf(partner)) !== null, 10_000);
  const off = await gate(partner);
  await h.applet({ pos: ['APP_OPTIONEX'] });
  await h.tab({ pos: ['Game'] });
  await h.click({ pos: ['WIDC_AUTOPK_ON'], flags: { wait: 1000 } });
  steps.optionsShot = await h.shot({ pos: ['pk-options'], flags: {} }).catch((e) => String(e.message ?? e));
  const on = { mode: (await me()).mode & FREEPK_MODE, gate: await gate(partner) };
  check(off === 0 && on.mode === FREEPK_MODE && on.gate === 2, `automatic P.K on: no Ctrl needed (${off} -> ${JSON.stringify(on)})`);
  await h.click({ pos: ['WIDC_AUTOPK_OFF'], flags: { wait: 1000 } });
  const again = { mode: (await me()).mode & FREEPK_MODE, gate: await gate(partner) };
  check(again.mode === 0 && again.gate === 0, `off again (${JSON.stringify(again)})`);
  await h.page.keyboard.press('Escape');

  // ---- 4. a duel outside the towns ------------------------------------------------------------------------------------------
  await sleep(6000);
  await gm('stat', 'str', 400);
  const duelId = await idOf(partner);
  const fame0 = [(await me()).fame, (await h.as2(() => me())).fame];
  await h.page.evaluate((i) => window.__flyffDebug.features.duelRequest(i), duelId);
  const asked = await until(() => h.as2(() => h.page.evaluate(() => window.__flyffDebug.features.duel().confirmOpen)), 8000);
  check(asked, 'the duel request reaches the partner outside a duel zone');
  if (asked) {
    await h.as2(() => h.click({ pos: ['WIDC_YES'], flags: { wait: 500 } }));
    const fight = await until(async () => (await gate(partner)) === 1, 12_000);
    check(fight, 'the fight begins after the countdown');
    await attack(partner, { ctrl: false });
    const won = await until(() => h.as2(async () => (await me()).dead), 25_000);
    check(won, 'VSixTest wins the duel');
    await sleep(1000);
    const fame1 = [(await me()).fame, (await h.as2(() => me())).fame];
    steps.duelFame = { fame0, fame1 };
    check(fame1[0] === fame0[0] + 5 && fame1[1] === fame0[1] - Math.max(1, Math.trunc(fame0[1] * 0.05)), `duel fame +5 / -5 % (${JSON.stringify(steps.duelFame)})`);
    check((await me()).karma === 0 && (await me()).enemies.length === 0, 'a duel costs no karma and starts no PK session');
    await h.click({ pos: ['WIDC_YES'], flags: { wait: 500 } }).catch(() => {});
  }

  // ---- 5. a kill 80+ levels apart --------------------------------------------------------------------------------------------
  await asGm2(setup2(0, 200));
  // the second duel ends when VSixTest leaves the zone (it loses): for 10 s neither may strike an innocent first
  await sleep(1500);
  await gm('level', 'mercenary', 30);
  await gm('stat', 'sta', 200);
  await gm('PvpParam', 10, 0);
  await gm('heal');
  await h.page.evaluate((i) => window.__flyffDebug.features.duelRequest(i), await idOf(partner));
  if (check(await until(() => h.as2(() => h.page.evaluate(() => window.__flyffDebug.features.duel().confirmOpen)), 8000), 'a second duel is asked')) {
    await h.as2(() => h.click({ pos: ['WIDC_YES'], flags: { wait: 500 } }));
    await until(async () => (await gate(partner)) === 1, 12_000);
    const famePartner = (await h.as2(() => me())).fame;
    await gm('teleport', 1, 6968, 3328);
    const ended = Date.now();
    check(await until(() => h.as2(async () => (await me()).fame > famePartner), 5000, 100), 'leaving the zone loses the duel');
    // known bug (any version): after a teleport away and back within about a second the others keep the old position
    await sleep(Math.max(0, 3000 - (Date.now() - ended)));
    await gm('teleport', 1, FIELD[0], FIELD[1]);
    // the partner's client must show VSixTest back in the field (it keeps the old position in town for a moment)
    const back = await h.as2(() =>
      until(
        () =>
          h.page.evaluate(([n, x, z]) => {
            const e = window.__flyffDebug.entities('player').find((p) => p.name === n);
            return e !== undefined && Math.hypot(e.pos[0] - x, e.pos[2] - z) < 5;
          }, [main, ...FIELD]),
        8000,
        100,
      ),
    );
    log('VSixTest back in the field after', Date.now() - ended, back);
    const hp0 = (await me()).hp;
    await h.as2(() => attack(main, { ctrl: true, holdMs: 800, tries: 1 })).catch((e) => log('strike in the limit', String(e.message ?? e)));
    const inLimit = { at: Date.now() - ended, hp: [hp0, (await me()).hp], karma: (await h.as2(() => me())).karma };
    check(inLimit.at < 9500 && inLimit.hp[0] === inLimit.hp[1] && inLimit.karma === 0, `no first strike within 10 s of the duel (${JSON.stringify(inLimit)})`);
    await stopFight();
    await sleep(Math.max(0, 11_000 - (Date.now() - ended)));
    await h.as2(() => attack(main, { ctrl: true, holdMs: 2500 }));
    const karmaAfter = (await h.as2(() => me())).karma;
    check(karmaAfter === -50, `after it the strike lands (partner karma ${karmaAfter})`);
    await stopFight();
    await sleep(6000);
  }
  // (the next fight starts clean: karma 0, no session)
  await asGm2(setup2(0, 200));
  await gm('level', 'knight', 115);
  await gm('stat', 'str', 400);
  await gm('PvpParam', 10, 0);
  await sleep(1000);
  await attack(partner, { ctrl: true, holdMs: 3000 });
  const killed = await until(() => h.as2(async () => (await me()).dead), 25_000);
  check(killed, 'the level 115 kills the level 30');
  await sleep(1000);
  const f = { killer: await me(), victim: await h.as2(() => me()) };
  steps.gapKill = { killer: f.killer.fame, victim: f.victim.fame, karma: f.killer.karma };
  check(f.killer.fame === 11 && f.victim.fame === 198, `fame: killer 10 -> ${f.killer.fame} (+1), victim 200 -> ${f.victim.fame} (-1 %)`);
  check(f.killer.karma === -2050, `the kill costs -2050 karma (${f.killer.karma})`);
  check(f.killer.enemies.length === 0 && f.victim.enemies.length === 0, 'the death ended the session on both clients');
  await h.as2(() => revive());

  // ---- 6. the Scroll of Forgiveness --------------------------------------------------------------------------------------------
  const scrolls = () =>
    h.page.evaluate((id) => {
      const it = (window.__flyffDebug.features.inventory().bag ?? []).find((x) => x && x.itemId === id);
      return it ? { slot: it.slot, count: it.count ?? it.num ?? 1 } : null;
    }, SCROLL_FORGIVE);
  await gm('createitem', SCROLL_FORGIVE, 2);
  const s0 = await scrolls();
  steps.scroll = { s0 };
  if (check(s0 !== null, `the scroll is in the bag (${JSON.stringify(s0)})`)) {
    const use = () => h.page.evaluate((s) => window.__flyffDebug.features.inventoryUse(s), s0.slot);
    await use();
    await sleep(2500);
    const k1 = (await me()).karma;
    const s1 = await scrolls();
    check(k1 >= -1999 && k1 <= -1990, `ColdHearted -2050 -> the threshold of the next grade (${k1})`);
    check(s1?.count === s0.count - 1, `one scroll used (${JSON.stringify(s1)})`);
    await gm('PvpParam', 10, 0);
    await use();
    await sleep(2500);
    const s2 = await scrolls();
    check((await me()).karma === 0 && s2?.count === s1?.count, `a normal player keeps the scroll (${JSON.stringify(s2)})`);
  }

  // ---- 7. the Logout button outside a safety zone ---------------------------------------------------------------------------------
  await asGm2(setup2(0, 0));
  const logout = await h.as2(async () => {
    const r = await h.page.evaluate(() => window.__flyffDebug.features.requestLogout());
    await sleep(1500);
    const l = await h.page.evaluate(() => window.__flyffDebug.features.logout());
    const ui = (await h.ui()).map((w) => w.app ?? w.name ?? w.title);
    return { r, l, ui };
  });
  steps.logout = logout;
  check(logout.r === 'countdown' && logout.l.counting === true && logout.l.secondsLeft >= 7, `Logout outside a safety zone counts down (${JSON.stringify(logout)})`);
  const left = await until(() => h.as2(async () => (await h.page.evaluate(() => window.__flyffDebug.state())) === 'CharSelect'), 20_000);
  check(left, 'then the partner is at the character selection');

  // ---- restore ---------------------------------------------------------------------------------------------------------------------
  await h.closeSecond();
  await gm('PvpParam', 0, 0);
  await gm('level', 'mercenary', 30);
  await gm('teleport', 1, 6968, 3328);
  return { verdict: problems.length === 0 ? 'pass' : 'problems', steps, problems };
}
