// The 2006 conversation window (v6): its size, the offers as plain keys, a chosen quest and a running one, clicked by the mouse at Mikyel's.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario dialog-v6
export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const dialog = () => h.page.evaluate(() => window.__flyffDebug.features.dialog());
  const open = async () => {
    const near = await h.goto({ pos: ['Mikyel'], flags: { kind: 'npc' } });
    await sleep(1200);
    await h.page.evaluate((id) => window.__flyffDebug.features.npcMenuRun(0, id), near.id);
    for (let i = 0; i < 20 && !((await dialog()).keys.length || (await dialog()).answers.length); i++) await sleep(300);
    await sleep(1200);
  };
  /** A real click on a key word. */
  const clickKey = async (index) => {
    await h.page.getByTestId('dialog-key').nth(index).click({ force: true });
    await sleep(1300);
  };

  await h.login();
  await h.gm({ pos: ['level', 'vagrant', '7'] });
  await h.gm({ pos: ['RemoveAllQuest'] });
  await sleep(1500);
  await open();
  const size = await h.page.evaluate(() => {
    const f = document.querySelector('[data-testid="dialog-surface"]')?.closest('.wnd');
    return f ? [f.offsetWidth, f.offsetHeight] : null;
  });
  check(size?.[0] === 512 && size?.[1] === 272, `the window is 512 x 272 (${JSON.stringify(size)})`);
  let d = await dialog();
  check(d.keys.filter((k) => k.key === 'QUEST_BEGIN').length === 2 && d.newQuests.length === 0, `offers are keys: ${d.keys.map((k) => k.word).join(', ')}`);
  await h.shot({ pos: ['dialog-v6-offers'] });
  await clickKey(d.keys.findIndex((k) => k.word === 'Introduction'));
  check((await dialog()).text?.includes('Mikyel'), 'a key of the script answers');
  await h.shot({ pos: ['dialog-v6-key'] });
  d = await dialog();
  await clickKey(d.keys.findIndex((k) => k.questId === 2000));
  d = await dialog();
  check(d.answers[0]?.key === 'QUEST_BEGIN_YES', 'a click on an offer opens the quest');
  await h.shot({ pos: ['dialog-v6-begin'] });
  await h.page.evaluate(() => window.__flyffDebug.features.dialogAct({ kind: 'answer', index: 0 }));
  await sleep(1300);
  await h.page.keyboard.press('Escape');
  await sleep(600);
  await open();
  d = await dialog();
  check(d.answers.length === 1 && d.answers[0].key === 'QUEST_END', `the running quest comes first: ${d.text?.slice(0, 60)}`);
  await h.shot({ pos: ['dialog-v6-running'] });
  await h.gm({ pos: ['RemoveAllQuest'] }).catch(() => {});
  await h.relog();
  if (problems.length) throw new Error(problems.join('; '));
  return 'ok';
}
