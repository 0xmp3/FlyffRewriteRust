// Ours: the buffs of the selected target under its gauge (web/src/ours/hud/targetBuffs.ts; retail V15 `CWndWorld::RenderMoverBuff`).
//
//   node tools/agent/harness.mjs scenario target-buffs
//
// Run it on a test home of its own ports (docs/graphics-checks.md says how) with VS19's data. It needs a second account, in
// `second-account.txt` beside `gfx-account.txt`, and both must be administrators. It changes both characters' jobs.
//
// The second player buffs itself, the first selects it and must see what the second has: the buff from before it came into view, those
// cast while it is selected, in retail's places (24 px, eight to a row), with a tooltip whose time runs; none while nothing is selected,
// and none when they are gone. Then a curse on a monster, pulsing as in retail (its time is under 20 seconds), and Dark Illusion, which
// hides a player's buffs from everybody but a game master.
//
//   --hidden   the other side of Dark Illusion: the first player is no game master and must see no buffs. Run it after an ordinary run
//              (which leaves both characters ready for it), with both accounts set to `player` while the server is down:
//              `flyff account set-auth <name> player --home <home>`, and back to `admin` afterwards.
//
// Not covered: the own buffs when the player selects itself, item and pet buffs, what a game master's transparency hides.

const FIRST = 'QuickStep';
const MORE = ['Patience', 'MentalSign', 'HeapUp', 'Haste', 'CatsReflex', 'Accuracy', 'CannonBall', 'BeefUp'];
const CURSE = 'HolyCross';
const HIDE = ['FastWalker', 'DarkIllusion'];
/** `II_WEA_CHEE_PLIM`: the skills of an Assist need a stick. */
const STICK = 181;
/** `II_WEA_BOW_WOODNE`: an Acrobat's support needs a bow or a yoyo. */
const BOW = 431;
const HERE = [6968, 3328];

const check = (ok, what, data) => {
  if (!ok) throw new Error(`${what}: ${JSON.stringify(data)}`);
};
const plain = (s) => s.replace(/[^a-z]/gi, '').toLowerCase();

export default async function (h, { flags }) {
  if (/:5173/.test(h.page.url())) throw new Error('not on the port of the game somebody plays');
  const read = (expr) => h.eval({ pos: [expr] });
  const until = (expr, ms = 8000) => h.until({ pos: [expr], flags: { ms } });
  const drawn = async () => (await read('d.features.targetBuffs()')).map((i) => ({ ...i, buff: i.key.split(':').slice(2).join(':') }));
  const own = () => read('d.features.buffs().own.map((b) => `${b.type}:${b.id}`)');
  const shows = (id, n) => until(`d.input.targeting().focus === ${id} && d.features.targetBuffs().length === ${n}`);

  const ready = async (job, weapon) => {
    await h.gm({ pos: ['lv', job, '60'] });
    await h.gm({ pos: ['skilllevelAll'] });
    await h.gm({ pos: ['rb'] });
    const worn = `d.features.inventory().equip.some((i) => i?.itemId === ${weapon})`;
    if (await read(worn)) return;
    const inBag = `d.features.inventory().bag.find((i) => i?.itemId === ${weapon})`;
    if (!(await read(inBag))) await h.gm({ pos: ['ci', String(weapon), '1'] });
    await until(inBag);
    await read(`d.agent.equip(${inBag}.objId)`);
    await until(worn);
  };
  const cast = async (name, target) => {
    const skills = await read('d.features.skillTree().skills');
    const s = skills.find((x) => plain(x.name) === plain(name));
    check(s, `no skill ${name}`, skills.map((x) => x.name));
    const seq = await read('d.agent.seq()');
    // refused while the last cast still runs: again until the server begins it
    for (let i = 0; i < 20; i++) {
      await read(`d.agent.useSkill(${s.index}, ${target})`);
      await h.sleep(400);
      const all = await read(`d.agent.events(${seq}).map((e) => e.text)`);
      if (all.some((t) => /useSkillNtf/.test(t) && t.includes(`"skillId":${s.id}`))) return s.id;
    }
    throw new Error(`${name} was never cast`);
  };

  /** Under Dark Illusion: the second player has two buffs; the first, with the second selected, sees `n` of them. */
  const hides = async (two, n) => {
    await h.as2(() => cast(HIDE[0], two));
    await h.pick({ pos: [two], flags: { turn: true } });
    await shows(two, 1);
    await h.as2(async () => {
      await cast(HIDE[1], two);
      await until(`d.features.buffs().own.length === ${HIDE.length}`);
    });
    await shows(two, n);
    check((await h.as2(own)).length === HIDE.length, 'Dark Illusion was over too soon', await h.as2(own));
    h.log('under Dark Illusion', { seen: await drawn(), target: await read('d.input.targeting().focus'), two });
  };

  await h.login();
  if (flags.hidden) {
    const other = await h.second({ file: 'second-account.txt', name: 'Bufftwo' });
    for (const who of [await read('d.session().authority'), await h.as2(() => read('d.session().authority'))]) {
      check(who < 76, '--hidden needs both accounts without game master rights', who);
    }
    await hides(other.self.objId, 0);
    await h.closeSecond();
    return { hidden: true };
  }
  await ready('ringmaster', STICK);
  await h.tp({ pos: ['7400', '3700'] });

  const two = (await h.second({ file: 'second-account.txt', name: 'Bufftwo' })).self.objId;
  await h.as2(async () => {
    await ready('ringmaster', STICK);
    await h.tp({ pos: HERE.map(String) });
    await cast(FIRST, two);
    await until('d.features.buffs().own.length === 1');
  });

  await h.tp({ pos: [String(HERE[0] + 3), String(HERE[1] + 3)] });
  await h.pick({ pos: [two], flags: { turn: true } });
  await shows(two, 1);
  h.log('a buff from before it came into view', await drawn());

  await h.as2(async () => {
    for (const name of MORE) await cast(name, two);
    await until(`d.features.buffs().own.length === ${1 + MORE.length}`);
  });
  await shows(two, 1 + MORE.length);
  const icons = await drawn();
  const has = await h.as2(own);
  check(JSON.stringify(icons.map((i) => i.buff)) === JSON.stringify(has), 'other buffs than the player has', { icons, has });
  // `Lpoint`: (width - 200) / 2 - 20, 44, and 24 on before each; back after the eighth
  const gauge = await read('d.features.targetFrame().gauge');
  icons.forEach((i, n) => {
    const at = { x: gauge.x + 4 + (n % 8) * 24, y: 44 + Math.floor(n / 8) * 24 };
    check(i.x === at.x && i.y === at.y, `icon ${n} is not where retail draws it`, { i, at });
  });
  h.log('nine buffs in two rows', icons.map((i) => i.icon));
  const shot = await h.shot({ pos: ['target-buffs'] });

  // the pointer rests on the first icon
  await h.page.mouse.move(icons[0].x + 12, icons[0].y + 12);
  await until('d.ui.tooltip() !== null');
  const tip = await read('d.ui.tooltip()');
  check(/\n\d\d:\d\d$/.test(tip), 'no time in the tooltip', tip);
  await h.shot({ pos: ['target-buffs-tooltip'] });
  await until(`![null, ${JSON.stringify(tip)}].includes(d.ui.tooltip())`, 3000);
  h.log('tooltip', { tip, later: await read('d.ui.tooltip()') });
  await h.page.mouse.move(400, 500);

  await h.key({ pos: ['Escape'] });
  await until('d.input.targeting().focus === null && d.features.targetBuffs().length === 0');
  h.log('none while nothing is selected');
  await h.pick({ pos: [two], flags: { turn: true } });
  await shows(two, 1 + MORE.length);

  await h.as2(() => h.gm({ pos: ['rb'] }));
  await shows(two, 0);
  h.log('gone with the buffs');

  // a monster cursed by the other player
  await h.as2(async () => {
    await h.gm({ pos: ['cn', 'MI_AIBATT1', '1', '0'] });
  });
  await until("d.entities().some((e) => e.name === 'Small Aibatt')");
  const monster = await read("d.entities().find((e) => e.name === 'Small Aibatt').objId");
  await h.as2(() => cast(CURSE, monster));
  await h.pick({ pos: [monster], flags: { turn: true } });
  await shows(monster, 1);
  h.log('a cursed monster', await drawn());
  // `m_nAlpha` 192 .. 32 of 255, 26.7 frames each way: a second and a half has all of it
  const pulse = await h.page.evaluate(async () => {
    const img = document.querySelector('.strip-entry[data-key^="target:"] > .strip-img');
    const seen = [];
    for (const t0 = performance.now(); performance.now() - t0 < 1500; ) {
      seen.push(Number(getComputedStyle(img).opacity));
      await new Promise(requestAnimationFrame);
    }
    return { min: Math.min(...seen), max: Math.max(...seen), duration: getComputedStyle(img).animationDuration };
  });
  check(pulse.min >= 0.12 && pulse.min < 0.2 && pulse.max > 0.68 && pulse.max < 0.76, "not retail's pulse", pulse);
  h.log('its pulse', pulse);
  await h.shot({ pos: ['target-buffs-monster'] });

  // a game master sees them all; and both are ready for `--hidden`
  await ready('acrobat', BOW);
  await h.as2(() => ready('acrobat', BOW));
  await hides(two, HIDE.length);

  await h.closeSecond();
  return { shot };
}
