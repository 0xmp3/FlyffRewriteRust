// The karma PK system of the v6 profile (`gameplay.game_version` < 8; flyff_rules::karma, combat/pvp/karma.rs) with
// two players through the real client: the harness account (VSixTest, admin) and a partner account (PkVictim, a
// normal player; account file `.dev-v6/pk-account.txt`, created with `flyff account create pkvictim`).
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario pk-karma-v6
//
// The partner gets GM rights only for its setup (level, STR, penya, place), through the server CLI, and loses them
// before the fight: staff never drop items when they die chaotic. Steps and checks:
//   1. both mercenaries of level 30 at karma 0 in a penalty-PK field west of Flaris; with `events.pk` switched off
//      live (admin API), the partner's Ctrl attack lands nothing and costs no karma (then PK back on);
//   2. the partner attacks VSixTest with Ctrl held: -50 karma for the new PK session;
//   3. the partner kills VSixTest: karma -2000 (ColdHearted, chaotic), and VSixTest sees it (SetKarma);
//   4. VSixTest (normal) kills the chaotic partner, no Ctrl needed: the partner drops 20 % of its penya on the ground
//      and VSixTest gains the grade gap (+4);
//   5. the partner revives at the lodestar: on Kebaras island (world 2), the only chaotic revival point;
//   6. VSixTest at -500 karma (Scoundrel) recovers +1 every 6 s.
// Result: { verdict, steps: {...}, problems }.
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';

const FIELD = [6700, 3300]; // west of Flaris town: Madrigal's default zone, penalty PK
const KEBARAS = 2; // WI_WORLD_KEBARAS
const EVE_PK = 11; // the event id of `events.pk` (GET /admin/api/events)

export default async function (h, { flags = {} }) {
  const { sleep, log } = h;
  const problems = [];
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
      const s = window.__flyffDebug.agent.store('self');
      const w = window.__flyffDebug.agent.store('world');
      return { name: s.name, karma: s.pk.karma, kills: s.pk.value, gold: Number(s.gold), dead: s.dead, hp: s.hp, world: w?.worldId ?? null, level: s.level, exp: Number(s.exp), deathLevel: s.deathLevel, deathExp: Number(s.deathExp) };
    });
  /** What this page sees of the player `name`: its object id and karma (the entity record, from spawn and SetKarma). */
  const seen = (name) =>
    h.page.evaluate((n) => {
      const e = window.__flyffDebug.entities('player').find((x) => x.name === n);
      return e ? { id: e.objId, karma: e.pk?.karma ?? null, chaotic: e.pk?.chaotic ?? null } : null;
    }, name);
  const near = async (name) => (await h.near({ flags: { n: 100 } })).find((e) => e.name === name) ?? null;
  // Ctrl stays held for `holdMs` after the click: the client checks the target again on each swing
  const attack = async (name, { ctrl, holdMs = 4000 }) => {
    const t = await near(name);
    if (!t) throw new Error(`${name} is not near`);
    if (ctrl) await h.page.keyboard.down('Control');
    try {
      for (let i = 0; ; i++) {
        try {
          await h.pick({ pos: [t.id], flags: { attack: true } });
          break;
        } catch (e) {
          // the target at the screen edge: turn the camera a little and try again
          if (i >= 3) throw e;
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
  const waitDead = async (getter, ms = 15_000) => {
    const until = Date.now() + ms;
    while (Date.now() < until) {
      if ((await getter())?.dead) return true;
      await sleep(250);
    }
    return false;
  };
  const revive = async () => {
    await h.click({ pos: ['WIDC_REVIVAL_TO_LODESTAR'], flags: { wait: 1500 } });
    for (let i = 0; i < 40 && (await me()).dead; i++) await sleep(250);
    await sleep(1500);
    await h.settle(60_000).catch(() => {});
  };
  const steps = {};

  // ---- 1. setup ----------------------------------------------------------------------------------------------------
  await h.login();
  const main = (await me()).name;
  if (main !== 'VSixTest') throw new Error(`the harness page plays ${main}; this scenario changes levels and karma: VSixTest only`);
  // staff characters start invincible (`MATCHLESS_MODE`): a hit would never land
  await h.leaveparty(); // party members cannot fight
  await h.arm();
  await gm('noundying');
  await gm('level', 'mercenary', 30);
  await gm('stat', 'str', 200);
  await gm('PvpParam', 0, 0);
  await gm('teleport', 1, FIELD[0], FIELD[1]);
  await h.settle();

  cli('account', 'set-auth', 'pkvictim', 'admin');
  const partner = flags.partner ?? 'PkVictim';
  await h.second({ file: 'pk-account.txt', name: partner });
  await h.as2(async () => {
    await gm('noundying');
    await gm('level', 'mercenary', 30);
    await gm('stat', 'str', 400);
    await gm('getgold', 100000);
    // some EXP: a player still below its last death (`IsAfterDeath`, here level 30 at 0 EXP after an earlier run)
    // gives its killer no karma
    await gm('addexp', 5000);
    await gm('PvpParam', 0, 0);
    await gm('teleport', 1, FIELD[0] + 2, FIELD[1] + 2);
    await h.settle();
  });
  cli('account', 'set-auth', 'pkvictim', 'player');
  await h.closeSecond();
  await h.second({ file: 'pk-account.txt', name: partner });
  const p0 = await h.as2(() => me());
  steps.setup = { main: await me(), partner: p0 };
  check(p0.karma === 0 && p0.level === 30, `partner ready (karma ${p0.karma}, level ${p0.level})`);

  // ---- 1b. PK switched off live (`events.pk`, event 11, the admin console's switch): no PK hit, no karma ---------------
  await h.admin('PUT', `/admin/api/events/${EVE_PK}`, { state: 0 });
  try {
    await gm('heal');
    const hp0 = (await me()).hp;
    // the client may refuse the attack itself (it reads EVE_PK too); either way nothing may land
    await h.as2(() => attack(main, { ctrl: true })).catch((e) => log('PK off: the attack did not start', String(e.message ?? e)));
    await sleep(2500);
    const off = { mainHp: [hp0, (await me()).hp], partnerKarma: (await h.as2(() => me())).karma };
    steps.pkOff = off;
    check(off.mainHp[1] === hp0 && off.partnerKarma === 0, `PK off: no PK hit and no karma (${JSON.stringify(off)})`);
    await h.as2(() => h.page.keyboard.press('Escape'));
  } finally {
    await h.admin('PUT', `/admin/api/events/${EVE_PK}`, { state: 1 });
  }
  await sleep(3000); // the attack mode of the refused swing ends before the real fight

  // ---- 2. + 3. the partner attacks and kills VSixTest -----------------------------------------------------------------
  await gm('heal');
  await h.as2(() => attack(main, { ctrl: true }));
  await sleep(1500);
  const afterHit = await h.as2(() => me());
  steps.attack = afterHit.karma;
  // the first hit of a session costs 50 (`IncSlaughterPoint2`), which makes the attacker semi-chaotic (Unsavory)
  check(afterHit.karma === -50 || afterHit.karma === -2050, `the first PK hit costs 50 karma: ${afterHit.karma}`);
  const mainDied = await waitDead(me, 30_000);
  check(mainDied, 'VSixTest died to the partner');
  await sleep(800);
  const afterKill = await h.as2(() => me());
  steps.kill = { partner: afterKill };
  // the kill then counts as semi-chaotic kills normal: -2000 more (v5 `IncSlaughterPoint`: OnAttacked runs before
  // OnDied, so a first kill always ends at -2050; the 2006 fan site: "-50 for Attacking ... -2000 for Killing")
  check(afterKill.karma === -2050, `killing a normal player in a penalty zone: -50 - 2000 = -2050: ${afterKill.karma}`);
  check(afterKill.kills >= 1, `the partner's kill count went up: ${afterKill.kills}`);
  const seenByMain = await seen(partner);
  steps.kill.seenByMain = seenByMain;
  check(seenByMain?.karma === -2050 && seenByMain?.chaotic === true, `VSixTest sees the partner as chaotic: ${JSON.stringify(seenByMain)}`);

  // VSixTest back in the field (a normal player revives in Flaris)
  await revive();
  steps.mainRevival = await me();
  check(steps.mainRevival.world === 1, `a normal player revives in Madrigal: world ${steps.mainRevival.world}`);
  await gm('teleport', 1, FIELD[0], FIELD[1]);
  await h.settle();
  await gm('heal');

  // ---- 4. VSixTest kills the chaotic partner --------------------------------------------------------------------------
  const p3 = await h.as2(() => me());
  const goldBefore = p3.gold;
  steps.partnerBeforeDeath = p3;
  const mainKarmaBefore = (await me()).karma;
  await attack(partner, { ctrl: false });
  const partnerDied = await waitDead(() => h.as2(() => me()), 30_000);
  check(partnerDied, 'the chaotic partner died');
  await sleep(1000);
  const p4 = await h.as2(() => me());
  const m4 = await me();
  steps.chaoticDeath = { goldBefore, goldAfter: p4.gold, mainKarma: [mainKarmaBefore, m4.karma] };
  check(p4.gold === goldBefore - Math.floor(goldBefore * 0.2), `the chaotic victim dropped 20 % of its penya: ${goldBefore} -> ${p4.gold}`);
  check(m4.karma === mainKarmaBefore + 4, `a normal killer of a ColdHearted gains the grade gap: ${mainKarmaBefore} -> ${m4.karma}`);
  const seeds = await h.page.evaluate(() =>
    window.__flyffDebug.entities('item').map((e) => ({ name: e.name, propId: e.propId })),
  );
  const gold = seeds.filter((e) => e.propId >= 12 && e.propId <= 15); // II_GOLD_SEED1..4
  steps.chaoticDeath.groundItems = seeds;
  check(gold.length > 0, `the penya lies on the ground: ${JSON.stringify(seeds)}`);

  // ---- 5. the chaotic partner revives on Kebaras ----------------------------------------------------------------------
  await h.as2(() => revive());
  const p5 = await h.as2(() => me());
  steps.kebaras = p5;
  check(p5.world === KEBARAS, `a chaotic player revives on Kebaras (world ${KEBARAS}): world ${p5.world}`);

  // ---- 6. recovery --------------------------------------------------------------------------------------------------
  await gm('PvpParam', 0, -500);
  await sleep(14_000);
  const m6 = await me();
  steps.recovery = m6.karma;
  check(m6.karma >= -499 && m6.karma <= -497, `Scoundrel recovers 1 karma per 6 s: -500 -> ${m6.karma} after 14 s`);

  // clean up: both back to karma 0 (the partner through GM rights again)
  await gm('PvpParam', 0, 0);
  cli('account', 'set-auth', 'pkvictim', 'admin');
  await h.closeSecond();
  await h.second({ file: 'pk-account.txt', name: partner });
  await h.as2(() => gm('PvpParam', 0, 0));
  await h.as2(() => gm('teleport', 1, 6968, 3328));
  cli('account', 'set-auth', 'pkvictim', 'player');
  await h.closeSecond();

  return { verdict: problems.length === 0 ? 'pass' : 'problems', steps, problems };
}
