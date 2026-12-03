// A left click on another monster during the auto-attack: before v11 it stops the attack and selects the monster, from v11 (`__CSC_VER11_2`)
// the monster is queued as the next target. And the battle music: always before v9, from v15 the option (off by default).
// Both profiles; it runs only on VSixTest and AgentOne.
const MI_GLAPHAN1 = 610;
const PLACE = [6835, 3305];

export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(600);
  };
  const mine = async () => (await h.near({ flags: { n: 200 } })).filter((e) => e.kind !== 'ctrl' && e.prop === MI_GLAPHAN1);
  const clean = async () => {
    for (const m of await mine()) await gm('rmvnpc', m.id);
  };
  const targeting = () => h.page.evaluate(() => ({ ...window.__flyffDebug.input.targeting() }));
  const music = () => h.page.evaluate(() => window.__flyffDebug.audio.music.filename);

  await h.login();
  const name = await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name);
  if (name !== 'VSixTest' && name !== 'AgentOne') throw new Error('VSixTest or AgentOne only');
  const early = name === 'VSixTest';
  await gm('undying');
  await gm('level', 'mercenary', 60);
  await gm('teleport', 1, ...PLACE);
  await h.settle();
  await clean(); // left by a broken run
  for (const dx of [-3, 3]) {
    await gm('teleport', 1, PLACE[0] + dx, PLACE[1] + 4);
    await gm('createnpc', MI_GLAPHAN1, 1, 0);
  }
  await gm('teleport', 1, ...PLACE);
  await h.settle();
  await sleep(1500);
  const [a, b] = await mine();
  if (!a || !b) throw new Error('two monsters expected');
  // a slow second single click on the target: before v7 no auto-attack (v5 starts it only by Ctrl or a double click; review part 6, N1),
  // on V15 it follows the auto-attack option
  await h.pick({ pos: [a.id], flags: { turn: true } });
  await sleep(800);
  await h.pick({ pos: [a.id], flags: { turn: true } });
  await sleep(300);
  const second = await targeting();
  log('after a slow second click', { autoAttack: second.autoAttack });
  if (early) check(!second.autoAttack, 'a slow second click starts no auto-attack');
  if (!early && second.autoAttack) {
    await h.page.keyboard.press('Escape'); // V15: the option's auto-attack; Esc drops the target before the real test
    await sleep(300);
  }
  log('before', { music: await music() });
  await h.pick({ pos: [a.id], flags: { attack: true, turn: true } });
  await sleep(2500);
  const track = await music();
  check(/bgmba/i.test(track ?? '') === early, `the battle music ${early ? 'plays' : 'is off'} (${track})`);
  check((await targeting()).autoAttack, 'the auto-attack runs');
  try {
    await h.pick({ pos: [b.id], flags: { turn: true } });
  } catch (e) {
    if (early || !String(e.message).includes('but the target is')) throw e; // V15 keeps the focus
  }
  const t = await targeting();
  log('after the click on the second', t);
  if (early) check(t.focus === b.id && !t.autoAttack && (t.nextTarget ?? null) === null, 'the second is selected, the attack stopped');
  else check(t.focus === a.id && t.autoAttack && t.nextTarget === b.id, 'the second is queued, the attack goes on');
  await h.shot({ pos: ['click-target'] });
  await clean();
  await h.relog();
  return { verdict: problems.length ? 'problems' : 'pass', problems };
}
