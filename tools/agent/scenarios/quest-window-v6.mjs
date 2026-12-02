// The 2006 quest window of the v6 profile (`WndQuestEarly`): size, chapters, conditions, rewards, Remove. VSixTest only; it begins and removes the
// quests below by GM command and leaves the others alone. By eye: the shots next to `v6-research/screens/quest-window-emulator-undated.png`.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario quest-window-v6
const EVERY = 500; // the 2006 test quest with a patrol zone, karma, the chaotic state, two kills and an item
const KARMA = 4001; // Kebaras, repeatable: 200 kills, karma +2000
const ITEMS = 54; // Weapon of Acrobat: 10 Twinkle Stones, 5 Peakyrinds, 1 Slain
const HIDDEN = 70; // hides its rewards (an item and penya)
const TWINKLE_STONE = 2950;
export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  /** The frame of the quest window: its size and text (the text controls draw only the visible lines: the wheel goes through them). */
  const frame = () =>
    h.page.evaluate(() => {
      const f = [...document.querySelectorAll('.wnd')].find((w) => w.textContent.includes('Quest Diary'));
      const r = f?.getBoundingClientRect();
      return f ? { size: [Math.round(f.offsetWidth), Math.round(f.offsetHeight)], at: [r.x, r.y], text: f.innerText } : null;
    });
  const allText = async () => {
    let out = '';
    for (const at of [[290, 280], [90, 320]]) {
      const f = await frame();
      await h.page.mouse.move(f.at[0] + at[0], f.at[1] + at[1]);
      for (let i = 0; i < 8; i++) {
        out += ` ${(await frame()).text}`;
        await h.page.mouse.wheel(0, 100);
        await sleep(40);
      }
      for (let i = 0; i < 8; i++) await h.page.mouse.wheel(0, -100);
      await sleep(60);
    }
    return out.replace(/\s+/g, ' ');
  };
  const row = (re) =>
    h.page.evaluate((src) => {
      const r = [...document.querySelectorAll('[role=treeitem]')].find((x) => new RegExp(src).test(x.textContent));
      const b = r?.querySelector('.tr-text')?.getBoundingClientRect();
      return b ? { x: b.x + 10, y: b.y + b.height / 2 } : null;
    }, re.source);
  const select = async (re) => {
    const p = await row(re);
    if (!p) throw new Error(`no tree row ${re}: ${(await frame())?.text}`);
    await h.page.mouse.click(p.x, p.y);
    await sleep(200);
    return allText();
  };
  const book = () => h.page.evaluate(() => window.__flyffDebug.features.quest());

  await h.login();
  const name = await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name);
  if (name !== 'VSixTest') throw new Error(`refusing to run on ${name}`);
  for (const id of [EVERY, KARMA, ITEMS, HIDDEN]) await h.gm({ pos: ['rq', String(id)] });
  await h.applet({ pos: ['APP_QUEST_EX_LIST'] });
  await sleep(500);
  const f = await frame();
  check(f?.size[0] === 432 && f.size[1] === 368, `the window is 432 x 368 (${JSON.stringify(f?.size)})`);

  await h.gm({ pos: ['bq', String(EVERY)] });
  await sleep(400);
  let text = await allText();
  log(`quest ${EVERY}: ${JSON.stringify(text)}`);
  check(/\(0,500\)/.test(text), 'the new quest opened its chapter, "(state,id)" for the GM');
  check(/Karma Point \(-?\d+ = -100\)/.test(text), 'the karma condition');
  check(/Crime Mode/.test(text), 'the chaotic condition');
  check(/Corrected Karma Point : 1000/.test(text), 'the karma reward');
  await h.shot({ pos: ['2006-quest-500'] });

  await h.gm({ pos: ['bq', String(KARMA)] });
  await sleep(400);
  text = await allText();
  log(`quest ${KARMA}: ${JSON.stringify(text)}`);
  check(/Hunting number \(0\/200\)/.test(text), 'the kill condition');
  check(/Karma Point/.test(text), 'its karma reward');
  await h.shot({ pos: ['2006-quest-4001'] });

  await h.gm({ pos: ['eq', String(KARMA)] });
  await sleep(400);
  text = await allText();
  log(`completed: ${JSON.stringify(text)}`);
  await h.shot({ pos: ['2006-quest-done'] });

  check(!/4001\)/.test(text), 'a repeatable quest leaves the list when it is done');

  // reached conditions are struck out
  await h.gm({ pos: ['bq', String(ITEMS)] });
  await h.gm({ pos: ['ci', String(TWINKLE_STONE), '10'] });
  await sleep(600);
  text = await allText();
  log(`quest ${ITEMS}: ${JSON.stringify(text)}`);
  check(/Twinkle Stone number \(\d+\/ ?10\)/.test(text), 'the item condition');
  await h.shot({ pos: ['2006-quest-items'] });

  // hidden rewards: "????" until the quest is completed
  await h.gm({ pos: ['bq', String(HIDDEN)] });
  await sleep(400);
  text = await allText();
  log(`quest ${HIDDEN}: ${JSON.stringify(text)}`);
  check(/Penya : \?\?\?\?|Item : \?\?\?\?/.test(text), 'the rewards are hidden');
  await h.shot({ pos: ['2006-quest-hidden'] });
  await h.gm({ pos: ['eq', String(HIDDEN)] });
  await sleep(400);
  text = await allText();
  log(`quest ${HIDDEN} done: ${JSON.stringify(text)}`);
  check(/This quest was completed/.test(text) && !/\?\?\?\?/.test(text), 'completed: the real rewards');
  await h.shot({ pos: ['2006-quest-completed'] });

  // Remove asks first
  await select(/\(0,500\)/);
  await h.click({ pos: ['WIDC_REMOVE'], flags: { wait: 300 } });
  await h.shot({ pos: ['2006-quest-remove'] });
  const ok = await h.page.evaluate(() => {
    const w = [...document.querySelectorAll('.wnd')].find((x) => x.textContent.includes('cancel quest'));
    const r = w?.getBoundingClientRect();
    return r ? [r.x + r.width * 0.37, r.y + r.height - 22] : null;
  });
  check(ok !== null, 'Remove asks first');
  if (ok) await h.page.mouse.click(ok[0], ok[1]); // Ok
  await sleep(600);
  const b = await book();
  check(!b.active.some((q) => q.id === EVERY), 'Remove and OK cancelled the quest');
  check(b.windows.quickInfo === false && b.windows.detail === null, 'no tracker, no detail window');
  for (const id of [KARMA, ITEMS, HIDDEN]) await h.gm({ pos: ['rq', String(id)] });
  await h.relog();
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
