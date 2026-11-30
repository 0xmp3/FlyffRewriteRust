// Kill timing: attack a Small Aibatt and record, every 30 ms, its HP as the client shows it, when it disappears from
// the monster list, and when new item entities (its drops) spawn. Prints the timeline; fails when the drop comes
// later than `maxMs` after the HP reached 0.
//   node tools/agent/harness.mjs scenario kill-timing [maxMs] [job] [level] [monster name] [x z]
//   FLYFF_KILL_STR=n (in the environment of the harness daemon) sets STR after the level: more hits per kill.
//   `swings` counts the client's MeleeAttackReq, `hits` the Damage messages: their gap is the server's hit delay.
export default async function (h, { pos }) {
  const maxMs = Number(pos[0] ?? 1500);
  const job = pos[1] ?? 'vagrant';
  const level = pos[2] ?? '2';
  const monster = pos[3] ?? 'Small Aibatt';
  const [tx, tz] = [pos[4] ?? '7128', pos[5] ?? '3333'];
  const ev = (fn, ...args) => h.page.evaluate(fn, ...args);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

  await h.login();
  await h.gm({ pos: ['level', job, level] });
  if (process.env.FLYFF_KILL_STR) await h.gm({ pos: ['stat', 'str', process.env.FLYFF_KILL_STR] });
  await h.gm({ pos: ['teleport', '1', tx, tz] });
  await sleep(2500);

  // the recorder runs in the page (samples are not limited by harness round trips); it follows the first target
  // that the clicks below select
  await ev(() => {
    const d = window.__flyffDebug;
    const t0 = performance.now();
    const tl = [];
    const before = new Set(d.entities().filter((e) => e.kind === 'item').map((e) => e.objId));
    let last = '';
    window.__killTargetId = null;
    const iv = setInterval(() => {
      const target = window.__killTargetId;
      if (target === null) return;
      const m = d.combat.mover(target);
      const drops = d.entities().filter((e) => e.kind === 'item' && !before.has(e.objId)).length;
      const swings = d.net().sent.meleeAttackReq ?? 0;
    const s = `${m ? `hp=${m.hp}` : 'gone'} drops=${drops} hits=${d.combat.stats().damages} swings=${swings}`;
      if (s !== last) {
        tl.push([Math.round(performance.now() - t0), s]);
        last = s;
      }
    }, 30);
    setTimeout(() => clearInterval(iv), 70_000);
    window.__killTimeline = tl;
  });

  // an on-screen Small Aibatt near the screen centre; the name is drawn above the model, so walk down from the label
  // until a click selects it, then double-click the same spot (attack). Hover first: the client picks on its next frame.
  const onScreen = async () =>
    (await h.labels({ flags: { grep: monster } })).filter((l) => l.x > 100 && l.x < 1180 && l.y > 150 && l.y < 650);
  let labels = await onScreen();
  // not in view: turn the camera (left arrow) until one is
  for (let i = 0; i < 16 && !labels.length; i++) {
    await h.page.keyboard.down('ArrowLeft');
    await sleep(250);
    await h.page.keyboard.up('ArrowLeft');
    await sleep(200);
    labels = await onScreen();
  }
  if (!labels.length) throw new Error(`no ${monster} on screen`);
  labels.sort((a, b) => Math.hypot(a.x - 640, a.y - 400) - Math.hypot(b.x - 640, b.y - 400));
  // a label's x is the left edge of the name: the model sits about 35 px right of it
  const x = labels[0].x + 35;
  let id = null;
  for (const dy of [30, 20, 45, 60, 80]) {
    const y = labels[0].y + dy;
    await h.page.mouse.move(x, y);
    await sleep(120);
    await h.page.mouse.click(x, y);
    await sleep(120);
    id = await ev(() => window.__flyffDebug.input.targeting().focus);
    if (id !== null) {
      await ev((t) => {
        window.__killTargetId = t;
      }, id);
      await h.page.mouse.dblclick(x, y);
      break;
    }
  }
  if (id === null) throw new Error(`clicking below (${x}, ${labels[0].y}) selected nothing`);
  h.log('attacking', { id, x, y: labels[0].y });

  // wait for the drop (or 60 s)
  for (let i = 0; i < 120; i++) {
    await sleep(500);
    const tl = await ev(() => window.__killTimeline);
    if (tl.some(([, s]) => !s.includes('drops=0'))) break;
  }
  await sleep(1500);
  const tl = await ev(() => window.__killTimeline);
  h.log('timeline', tl);
  const zero = tl.find(([, s]) => s.startsWith('hp=0'))?.[0];
  const drop = tl.find(([, s]) => !s.includes('drops=0'))?.[0];
  const gone = tl.find(([, s]) => s.startsWith('gone'))?.[0];
  const result = { target: id, hpZeroMs: zero, dropMs: drop, goneMs: gone, dropAfterZeroMs: drop - zero };
  if (zero === undefined) throw new Error(`the target never reached 0 HP: ${JSON.stringify(tl)}`);
  if (drop === undefined) throw new Error(`no drop: ${JSON.stringify(tl)}`);
  if (drop - zero > maxMs) throw new Error(`drop ${drop - zero} ms after 0 HP (max ${maxMs}): ${JSON.stringify(result)}`);
  return result;
}
