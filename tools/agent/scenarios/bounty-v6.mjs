// The bounty board of the v6 profile (pre-v8 karma PK system; server combat/pvp/bounty.rs, client features/pvp/bounty) with two
// players: the harness account (VSixTest) and the partner account (PkVictim, `.dev-v6/pk-account.txt`; see pk-karma-v6).
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario bounty-v6
//
//   1. both mercenaries of level 30 at karma 0 in the penalty-PK field west of Flaris;
//   2. the partner kills VSixTest (Ctrl): the partner becomes VSixTest's murderer;
//   3. VSixTest at the Guardian Master (Flaris): "Set a bounty" opens the input window for the partner; 10 000 penya and a message,
//      Yes, the lapse warning OK: 11 000 penya leave the purse (the 10 % fee is destroyed);
//   4. "Bounty list": the partner is on the board;
//   5. a double click on the row (the probe hook `bountyLocate`), Yes: 1 000 penya, the partner's position (same world);
//   6. VSixTest kills the now chaotic partner: a P.K Reward lies where it died; picked up it pays the 10 000; the notice reaches all;
//   7. the board no longer lists the partner.
// Result: { verdict, steps, problems }.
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
          if (i >= 12) throw e;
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

  const bounty = () => h.page.evaluate(() => window.__flyffDebug.features.bounty());
  const appOpen = async (app) => (await h.ui()).some((w) => w.app === app);
  const waitFor = async (pred, ms = 10_000) => {
    const until = Date.now() + ms;
    let v = await pred();
    while (!v && Date.now() < until) {
      await sleep(300);
      v = await pred();
    }
    return v;
  };
  const GUARDIAN_MASTER = 'Guardian Master';
  const MMI_INPUT_REWARD = 21;
  const MMI_SHOW_REWARD = 22;
  const APP_REWARD_INPUT = 465;
  const APP_WANTED = 467;
  const APP_WANTED_CONFIRM = 469;
  const II_GOLD_REWARD = 10382;
  const BOUNTY = 10_000;
  /** The Guardian Master's menu entry `mmi`, as a click in its popup runs it. */
  /** Escape until no message box and no bounty window is open (they would sit over the world or a new window). */
  const closeWindows = async () => {
    for (let i = 0; i < 8; i++) {
      const open = (await h.ui()).filter((w) => [500, APP_REWARD_INPUT, APP_WANTED, APP_WANTED_CONFIRM].includes(w.app));
      if (open.length === 0) return;
      const app = open[open.length - 1].app;
      // a message box closes with its OK (id 1), the windows with the close button of the title bar
      const target =
        app === 500
          ? h.page.locator('.wnd[data-app="500"] .ctrl[data-id="1"]').last()
          : h.page.locator(`.wnd[data-app="${app}"] .wnd-tbtn[aria-label="Close"]`).last();
      await target.click({ timeout: 3000 }).catch(() => h.page.keyboard.press('Escape'));
      await sleep(400);
    }
  };
  const menu = async (mmi) => {
    await closeWindows();
    const npc = await h.goto({ pos: [GUARDIAN_MASTER], flags: { kind: 'npc' } });
    await sleep(800);
    await h.page.evaluate(([m, id]) => window.__flyffDebug.features.npcMenuRun(m, id), [mmi, npc.id]);
    await sleep(1200);
  };

  // ---- 2. the partner kills VSixTest: the partner is now VSixTest's murderer --------------------------------------------
  await gm('heal');
  await h.as2(() => attack(main, { ctrl: true }));
  check(await waitDead(me, 30_000), 'VSixTest died to the partner');
  await sleep(800);
  await revive();
  check((await me()).world === 1, 'VSixTest revived in Madrigal');

  // ---- 3. the bounty: Guardian Master -> "Set a bounty" -> the input window -> Yes -> the warning -> OK -----------------
  const gold0 = (await me()).gold;
  await menu(MMI_INPUT_REWARD);
  check(await waitFor(() => appOpen(APP_REWARD_INPUT)), 'the bounty input window opens for the last killer');
  const target = (await h.ui()).find((w) => w.app === APP_REWARD_INPUT)?.controls?.find((c) => c.name === 'WIDC_STATIC_TARGETNAME')?.text;
  check(target === partner, `the input window names the killer (${target})`);
  await h.type({ pos: ['WIDC_EDIT1', String(BOUNTY)], flags: { app: APP_REWARD_INPUT } });
  await h.type({ pos: ['WIDC_EDIT2', 'harness bounty'], flags: { app: APP_REWARD_INPUT } });
  await h.click({ pos: ['WIDC_BUTTON1'], flags: { app: APP_REWARD_INPUT, wait: 800 } });
  check(await waitFor(() => appOpen(490)), 'the lapse warning asks to confirm'); // APP_COMMITEM_DIALOG
  await h.click({ pos: ['WIDC_BUTTON_OK'], flags: { wait: 1500 } });
  const gold1 = (await waitFor(async () => {
    const s = await me();
    return s.gold !== gold0 ? s : null;
  })) ?? (await me());
  check(gold0 - gold1.gold === BOUNTY + BOUNTY / 10, `the bounty and its 10 % fee are paid: ${gold0} -> ${gold1.gold}`);

  // ---- 4. the board ------------------------------------------------------------------------------------------------------
  await menu(MMI_SHOW_REWARD);
  check(await waitFor(() => appOpen(APP_WANTED)), 'the bounty board opens');
  const list = (await bounty()).lastList;
  const row = list.findIndex((r) => r.name === partner);
  check(row >= 0 && list[row].gold >= BOUNTY && list[row].msg !== '', `the partner is on the board: ${JSON.stringify(list[row])}`);
  // the deposits add up over runs (the payout of an earlier run may have lapsed, or a run stopped before it)
  const onBoard = row >= 0 ? list[row].gold : BOUNTY;

  // ---- 5. locate: a double click on the row -> the confirm window -> Yes: 1 000 penya, the position -------------------------
  const gold2 = (await me()).gold;
  await h.page.evaluate((i) => window.__flyffDebug.features.bountyLocate(i), row);
  check(await waitFor(() => appOpen(APP_WANTED_CONFIRM)), 'the position query asks to confirm');
  await h.click({ pos: ['WIDC_BUTTON1'], flags: { app: APP_WANTED_CONFIRM, wait: 1500 } });
  const info = await waitFor(async () => {
    const b = await bounty();
    return b.infos > 0 ? b : null;
  });
  const gold3 = (await me()).gold;
  check(info?.lastInfo === 'same' && gold2 - gold3 === 1000, `the position of an online player in the same world, for 1 000 penya (${info?.lastInfo}, ${gold2} -> ${gold3})`);
  await closeWindows();

  // ---- 6. VSixTest kills the chaotic partner: the P.K Reward falls where it died ----------------------------------------
  await gm('teleport', 1, FIELD[0], FIELD[1]);
  await h.settle();
  await gm('heal');
  await attack(partner, { ctrl: false });
  check(await waitDead(() => h.as2(() => me()), 30_000), 'the wanted partner died');
  await sleep(1500);
  const ground = await h.page.evaluate(() => window.__flyffDebug.entities('item').map((e) => e.propId));
  check(ground.includes(II_GOLD_REWARD), `a P.K Reward lies on the ground (${JSON.stringify(ground)})`);
  // the partner's corpse lies over the reward and takes the click: the partner revives first (on Kebaras); the partner's own
  // penya (a chaotic victim drops 20 %) lies on the same spot too: picked up first
  await h.as2(() => revive());
  await sleep(1500);
  await h.loot({ flags: { range: 25, props: '12,13,14,15' } });
  await sleep(1000);
  const gold4 = (await me()).gold;
  let gold5 = gold4;
  for (let i = 0; i < 4 && gold5 === gold4; i++) {
    await sleep(1500); // the pickup of the seeds plays out first
    // every reward in view: the client may still list one an earlier run picked up (a stale ground item)
    const loot = await h.loot({ flags: { range: 25, props: String(II_GOLD_REWARD) } });
    log('loot', loot);
    await sleep(1000);
    gold5 = (await me()).gold;
  }
  check(gold5 - gold4 >= onBoard, `the reward pays the bounty (${onBoard}): ${gold4} -> ${gold5}`);
  const lines = JSON.stringify((await h.state()).chat ?? []);
  check(lines.includes('as a reward'), `every player reads the payout notice (${lines.slice(-300)})`);

  // ---- 7. the entry is gone -----------------------------------------------------------------------------------------------
  await menu(MMI_SHOW_REWARD);
  await waitFor(() => appOpen(APP_WANTED));
  const after = (await bounty()).lastList;
  check(!after.some((r) => r.name === partner), `the paid bounty left the board (${after.length} left)`);
  await closeWindows();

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
