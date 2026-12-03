// Heron's quests on Kebaras island (v6 profile, the pre-v8 karma PK system; PropQuest-DungeonandPK.inc 4000-4037)
// through the real dialogs, with the harness character VSixTest (a level 30 Mercenary):
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     FLYFF_GAMEDATA=$PWD/.dev-v6/agent/gamedata node tools/agent/harness.mjs scenario kebaras-quests-v6 [--kills N]
//
//   1. What Heron offers at level 30 by karma: 0 -> only the key quest 4035; -2050 (chaotic, <= -2000) -> 4001
//      "Hunting the monsters(+2000)" and 4035; -50 (chaotic, > -2000) -> 4018 "...(recover the Karma point up to 0)"
//      and 4035. Every Kebaras quest needs level 15 (the bands start at 15, 22, 27, ...).
//   2. 4001 at -2050: 200 Criminal MrPumpkin (by /aroundkill: real kills, real quest counts), hand in: karma +2000.
//   3. 4018 at -50: 50 Criminal MrPumpkin, hand in: karma set to 0.
//   4. 4035 at 0: Beads of Sin picked up from their ground spawn west of the camp (WdKebaras.rgn: 10 every 600 s,
//      half at a time), the rest topped up by /ci (listed in `topUps`), hand in: 30 Beads taken, a Key of Kebaras
//      Island given.
//   5. The warp pad at (790, 833), used with a held click: without a key it refuses; with the key it sends the player
//      to Flaris (6961, 3413) and eats the key.
// `--kills N` caps the kill goals for a quick check of the dialog part (the hand-ins then fail: not a pass).
// `--parts offers,penance,reset,key,warp` runs only those parts (default all; `key` also checks the warp's refusal
// while the bag holds no key; `warp` alone makes a key by /ci).
// Result: { verdict, checks, topUps, problems }.

const QS_END = 14;
const KEBARAS = 2;
const PUMPKIN = 671; // MI_PK_MRPUMPKIN, level 27, ten at (1058..1207, 1530..1572)
const BEAD = 10386; // II_SYS_SYS_QUE_KARMABALL
const KEY = 10422; // II_SYS_SYS_KEY_PKENTRANCE
const HERON = 'Heron';
const BEADS_AT = [1214, 1376];
const WARP = { at: [795, 838], to: [6961, 3413] }; // the Flaris warp of WdKebaras.dyo

export default async function (h, { flags = {} }) {
  const { sleep, log } = h;
  const problems = [];
  const checks = {};
  const topUps = [];
  const check = (ok, what) => {
    checks[what] = !!ok;
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
    return ok;
  };
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...words) => {
    await h.gm({ pos: words.map(String) });
    await sleep(500);
  };
  const me = () =>
    ev(() => {
      const s = window.__flyffDebug.agent.store('self');
      const w = window.__flyffDebug.agent.store('world');
      const p = window.__flyffDebug.self()?.pos ?? [0, 0, 0];
      return { name: s.name, level: s.level, job: s.job, karma: s.pk.karma, world: w?.worldId ?? s.worldId, pos: [Math.round(p[0]), Math.round(p[2])] };
    });
  const quest = (id) =>
    ev((qid) => {
      const s = window.__flyffDebug.agent.store('quest');
      const a = s.active.find((x) => x.id === qid);
      return { active: a ? { state: a.state, kills: a.kills } : null, done: s.completed.includes(qid) };
    }, id);
  const count = (item) =>
    ev(
      (it) =>
        window.__flyffDebug.agent
          .store('inventory')
          .container.items.filter((s) => s?.itemId === it)
          .reduce((n, s) => n + s.num, 0),
      item,
    );
  const setKarma = async (k) => {
    await gm('p_Param', 0, k);
    for (let i = 0; i < 10 && (await me()).karma !== k; i++) await sleep(300);
  };

  // ---- dialog (as quest-run) ---------------------------------------------------------------------------------------
  const dialog = () => ev(() => window.__flyffDebug.features.dialog());
  const act = async (click) => {
    await ev((c) => window.__flyffDebug.features.dialogAct(c), click);
    await sleep(900);
  };
  /**
   * Closes the NPC dialog when one is open, with the X of its window ("Conversation", APP_DIALOG_EX 696) as a player
   * does: after a quest is accepted Escape no longer closes it, and the open window takes the clicks meant for the
   * world (ground items, the warp pad).
   */
  const closeDialog = async () => {
    for (let i = 0; i < 3 && (await dialog()).open; i++) {
      const box = await ev(() => {
        const w = [...document.querySelectorAll('.wnd[data-app="696"]')].find((e) => e.dataset.visible !== 'false');
        const r = w?.getBoundingClientRect();
        return r ? { x: r.right - 12, y: r.top + 10 } : null;
      });
      if (box) await h.page.mouse.click(box.x, box.y);
      else await h.page.keyboard.press('Escape');
      await sleep(500);
    }
  };
  const filled = async () => {
    const d = await dialog();
    return d.open && (d.text || d.keys.length || d.answers.length);
  };
  const openHeron = async () => {
    await closeDialog();
    const near = await h.goto({ pos: [HERON], flags: { kind: 'npc' } });
    for (let attempt = 0; attempt < 3; attempt++) {
      await sleep(500);
      if (attempt === 0) await ev((oid) => window.__flyffDebug.features.npcMenuRun(0, oid), near.id);
      else {
        await h.page.keyboard.press('Escape');
        await sleep(600);
        await h.pick({ pos: [near.id], flags: { talk: true } }).catch(() => ev((oid) => window.__flyffDebug.features.npcMenuRun(0, oid), near.id));
      }
      for (let i = 0; i < 8 && !(await filled()); i++) await sleep(400);
      if (await filled()) return;
    }
    throw new Error('the dialog of Heron stayed empty');
  };
  const gd = (await import('../gamedata.mjs?t=' + Date.now())).loadGamedata();
  const beginText = (id) => String(gd.quests[id]?.dialog?.[0] ?? '').slice(0, 40);
  /**
   * What Heron offers: the New Quest list, or, when one quest alone is new, the quest he opens at once
   * (`LaunchQuest` goes straight to `QUEST_BEGIN`), recognised by its first offer line.
   */
  const offers = async () => {
    await openHeron();
    for (let i = 0; i < 12 && (await dialog()).answers[0]?.key === 'QUEST_END'; i++) await act({ kind: 'answer', index: 0 });
    const d = await dialog();
    if (d.newQuestIds.length) return { list: [...d.newQuestIds].sort((a, b) => a - b), text: d.text };
    // before v15 the offers are plain keys
    const keys = d.keys.filter((k) => k.key === 'QUEST_BEGIN').map((k) => k.questId);
    if (keys.length) return { list: keys.sort((a, b) => a - b), text: d.text };
    const auto = Object.keys(gd.quests)
      .map(Number)
      .filter((id) => id >= 4000 && id <= 4037)
      .filter((id) => beginText(id) && d.text?.includes(beginText(id)));
    return { list: d.answers.some((a) => a.key === 'QUEST_BEGIN_YES') ? auto : [], text: d.text, auto: true };
  };
  /** Clicks through the open dialog until `want()`: quests by id, answers take the first (Yes / OK). */
  const drive = async (id, list, want) => {
    for (let i = 0; i < 10 && !(await want()); i++) {
      const d = await dialog();
      const ids = list === 'new' ? d.newQuestIds : d.currentQuestIds;
      // a hand-in takes only OK: with nothing to hand in, Heron offers the one new quest at once (Yes / No)
      const answer = d.answers.findIndex((a) => (list === 'new' ? a.key === 'QUEST_BEGIN_YES' : a.key === 'QUEST_END_COMPLETE'));
      if (answer >= 0) await act({ kind: 'answer', index: answer });
      else if (ids?.includes(id)) await act({ kind: 'quest', list, index: ids.indexOf(id) });
      // before v15 an offer is a plain key
      else if (list === 'new' && d.keys.some((k) => k.questId === id)) await act({ kind: 'key', index: d.keys.findIndex((k) => k.questId === id) });
      // before v15 the running quests come first, one per OK
      else if (d.answers[0]?.key === 'QUEST_END') await act({ kind: 'answer', index: 0 });
      else if (d.pages > 1 && d.page < d.pages - 1) await act({ kind: 'next' });
      else break;
    }
    return want();
  };
  const begin = async (id) => {
    await openHeron();
    const ok = await drive(id, 'new', async () => (await quest(id)).active !== null);
    return check(ok, `${id} begins through Heron's dialog`);
  };
  /** Hands `id` in; true once it is no longer active (the 4000s repeat: never in the completed list) or ended. */
  const handIn = async (id) => {
    const finished = async () => {
      const q = await quest(id);
      return q.done || q.active === null || q.active.state === QS_END;
    };
    for (let tries = 0; tries < 2 && !(await finished()); tries++) {
      await openHeron();
      await drive(id, 'current', finished);
      for (let i = 0; i < 10 && !(await finished()); i++) await sleep(500);
    }
    return finished();
  };
  const hunt = async (id, want) => {
    const cap = flags.kills ? Math.min(Number(flags.kills), want) : want;
    const kills = async () => (await quest(id)).active?.kills?.[0] ?? 0;
    for (let round = 0; round < 80 && (await kills()) < cap; round++) {
      await h.goto({ pos: [String(PUMPKIN)], flags: { kind: 'monster', offset: 3 } }).catch((e) => log('goto failed (retrying)', String(e.message ?? e)));
      await gm('aroundkill');
      await sleep(1500);
      if (round % 5 === 0) log(`quest ${id}: ${await kills()} / ${want} kills`);
    }
    const n = await kills();
    check(n >= want, `${id}: ${want} Criminal MrPumpkin killed (${n})`);
    return n >= want;
  };

  // ---- setup -------------------------------------------------------------------------------------------------------
  const parts = new Set(String(flags.parts ?? 'offers,penance,reset,key,warp').split(','));
  await h.login();
  const start = await me();
  if (start.name !== 'VSixTest') throw new Error(`refusing to run on ${start.name}: the scenario resets quests and karma of VSixTest only`);
  if (await ev(() => window.__flyffDebug.agent.store('self').dead)) throw new Error('VSixTest is dead: revive it first');
  if (start.level < 27 || start.level > 31) throw new Error(`VSixTest is level ${start.level}; the scenario needs 27-31 (quests 4001 / 4018)`);
  for (const q of [4001, 4018, 4035]) await gm('RemoveQuest', q);
  await gm('undying');
  await gm('onekill');
  await gm('teleport', KEBARAS, 1268, 1356);
  await sleep(2500);

  // 1. the offers by karma
  const expect = [
    [0, [4035]],
    [-2050, [4001, 4035]],
    [-50, [4018, 4035]],
  ];
  const offered = {};
  for (const [karma, want] of parts.has('offers') ? expect : []) {
    await setKarma(karma);
    const o = await offers();
    offered[karma] = o;
    check(JSON.stringify(o.list) === JSON.stringify(want), `karma ${karma}: Heron offers ${JSON.stringify(want)} (got ${JSON.stringify(o.list)})`);
  }

  // 2. the penance quest +2000
  if (parts.has('penance') && (await setKarma(-2050), await begin(4001))) {
    await hunt(4001, 200);
    const done = await handIn(4001);
    const k = (await me()).karma;
    check(done, '4001 handed in');
    // -50 is semi-chaotic and recovers +1 every few seconds
    check(k >= -50 && k <= -40, `4001: karma -2050 + 2000 = -50 (now ${k})`);
  }

  // 3. the reset quest
  if (parts.has('reset') && (await setKarma(-50), await begin(4018))) {
    await hunt(4018, 50);
    const done = await handIn(4018);
    const k = (await me()).karma;
    check(done, '4018 handed in');
    check(k === 0, `4018: karma set to 0 (now ${k})`);
  }

  // 4. the key quest (and, while the bag holds no key, the warp's refusal)
  const usePad = async () => {
    await closeDialog();
    await gm('teleport', KEBARAS, WARP.at[0], WARP.at[1]);
    await sleep(2500);
    const pad = async () => (await h.near({ flags: { kind: 'ctrl', n: 5 } })).find((c) => c.prop === 44) ?? null;
    let warp = await pad();
    if (!warp) return { found: false, focused: false };
    // the first click selects the pad, a held click on the selected pad uses it (the world input uses ground items
    // and ctrls on a press that spans a frame): the character walks onto it and the server checks the key
    let focused = false;
    for (let turn = 0; turn < 12 && !focused; turn++) {
      if (warp.screen) {
        await h.mouse({ pos: warp.screen.click, flags: { wait: 300 } });
        focused = (await ev(() => window.__flyffDebug.input?.targeting?.()?.focus ?? null)) === warp.id;
      }
      if (!focused) {
        await h.page.keyboard.down('ArrowLeft');
        await sleep(250);
        await h.page.keyboard.up('ArrowLeft');
        await sleep(200);
        warp = (await pad()) ?? warp;
      }
    }
    let used = false;
    if (focused) {
      await h.mouse({ pos: warp.screen.click, flags: { hold: 200, wait: 500 } });
      // the use is a `SetDestObjReq` on the pad (the walk onto it)
      const sent = await ev(() => window.__flyffDebug.test.sentLog(40));
      used = sent.some((m) => m.case === 'setDestObjReq' && m.json?.setDestObjReq?.targetObjId === warp.id);
    }
    let w = await me();
    for (let i = 0; i < 16 && w.world === KEBARAS; i++) {
      await sleep(500);
      w = await me();
    }
    return { found: true, focused, used, world: w.world, pos: w.pos };
  };
  if (parts.has('key')) {
    await setKarma(0);
    if ((await count(KEY)) === 0) {
      const r = await usePad();
      check(r.used && r.world === KEBARAS, `no key: the Flaris warp refuses (${JSON.stringify(r)})`);
    }
    const keys0 = await count(KEY);
    if (await begin(4035)) {
      const beads0 = await count(BEAD); // a Bead left in the bag by an earlier run counts as before
      // the Beads lie in the fenced field west of the camp: go next to one and pick it up like a player (Heron's
      // dialog closed first: an open dialog takes the clicks)
      await closeDialog();
      await gm('teleport', KEBARAS, BEADS_AT[0], BEADS_AT[1]);
      await sleep(2500);
      for (let tries = 0; tries < 14 && (await count(BEAD)) === beads0; tries++) {
        const bead = (await h.near({ flags: { kind: 'item', n: 20 } })).find((e) => e.prop === BEAD);
        if (!bead) {
          log('no Bead of Sin on the ground: waiting for the next wave');
          await sleep(30_000);
          continue;
        }
        await gm('teleport', KEBARAS, Math.round(bead.pos[0]), Math.round(bead.pos[2]) - 3);
        await sleep(3000); // the view of the new place settles first (an item leaving the view is not a pickup)
        const got = await h.loot({ flags: { range: 8, props: String(BEAD), max: 3 } });
        for (let i = 0; i < 10 && (await count(BEAD)) === beads0; i++) await sleep(300);
        log('bead pickup', { at: bead.pos, vanished: got.taken.length, bag: await count(BEAD) });
        if (flags.debug && tries < 2) log('shot', await h.shot({ pos: [`bead-${tries}`] }));
      }
      const picked = (await count(BEAD)) - beads0;
      check(picked >= 1, `Beads of Sin picked up from the ground spawn (${picked})`);
      const missing = 30 - (await count(BEAD));
      if (missing > 0) {
        await gm('createitem', BEAD, missing);
        topUps.push(`Bead of Sin x${missing} via /ci after ${picked} real pickups`);
      }
      await sleep(800);
      const beadsBefore = await count(BEAD);
      const done = await handIn(4035);
      await sleep(800);
      check(done, '4035 handed in');
      check(beadsBefore - (await count(BEAD)) === 30, `4035: 30 Beads of Sin taken (${beadsBefore} -> ${await count(BEAD)})`);
      check((await count(KEY)) === keys0 + 1, `4035: a Key of Kebaras Island given (${keys0} -> ${await count(KEY)})`);
    }
  }

  // 5. the key warp to Flaris
  if (parts.has('warp')) {
    if ((await count(KEY)) === 0) await gm('createitem', KEY, 1); // only when the key part did not run
    const keys1 = await count(KEY);
    const r = await usePad();
    check(r.used, 'the Flaris warp pad at (790, 833) is used (select, then a held click)');
    check(r.world === 1 && Math.hypot(r.pos[0] - WARP.to[0], r.pos[1] - WARP.to[1]) < 15, `the key warp sends to Flaris (${JSON.stringify(r)})`);
    await sleep(800);
    check((await count(KEY)) === keys1 - 1, `the warp eats one key (${keys1} -> ${await count(KEY)})`);
  }

  // ---- restore -----------------------------------------------------------------------------------------------------
  await gm('noonekill');
  await setKarma(0);
  await gm('teleport', 1, 6968, 3328);
  return { verdict: problems.length ? 'fail' : 'pass', checks, topUps, problems, offered };
}
