// The 2006 windows of the v6 profile (profiles/v6/lib/windows.mjs): opens each, checks its size against the 2006 resdata.inc and takes a
// screenshot to compare with `v6-research/screens` by eye. Party and trade need the partner account (PkVictim, see pk-karma-v6).
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario ui-2006-v6
const FIELD = [6700, 3300];
export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const until = async (fn, ms = 10_000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(250)) if (await fn()) return true;
    return false;
  };
  const party = () => h.page.evaluate(() => window.__flyffDebug.features.party());
  const trade = () => h.page.evaluate(() => window.__flyffDebug.features.trade());
  /** The size of the frame whose title reads `title`. */
  const size = (title) =>
    h.page.evaluate((t) => {
      const f = [...document.querySelectorAll('.wnd')].find((w) => w.textContent.includes(t));
      return f ? [Math.round(f.offsetWidth), Math.round(f.offsetHeight)] : null;
    }, title);
  /** Picks an entry of the player menu (right click on the partner). */
  const menu = async (re) => {
    const at = await h.page.evaluate(() => {
      const e = window.__flyffDebug.entities('player').find((x) => x.name === 'PkVictim');
      return e?.objId ?? null;
    });
    const near = (await h.near({ pos: ['PkVictim'], flags: {} }));
    const hit = (near.entities ?? near).find?.((x) => x.id === at || x.name === 'PkVictim');
    const c = hit?.screen?.click;
    if (!c) throw new Error(`PkVictim is not on screen: ${JSON.stringify(near).slice(0, 300)}`);
    await h.page.mouse.click(c[0] ?? c.x, c[1] ?? c.y, { button: 'right' });
    await sleep(600);
    const items = await h.page.evaluate(() => window.__flyffDebug.features.partyPoints().menu);
    const item = items.find((i) => re.test(i.text));
    if (!item) throw new Error(`no menu entry ${re}: ${JSON.stringify(items)}`);
    await h.page.mouse.click(item.x, item.y);
    await sleep(800);
  };

  await h.login();
  await h.gm({ pos: ['teleport', '1', String(FIELD[0]), String(FIELD[1])] });
  await h.settle();
  for (const [app, title, w, ht] of [
    ['APP_STATUS1', ' Lv', 192, 112],
    ['APP_CHARACTER3', 'Character', 192, 192],
    ['APP_SKILL3', 'Skill Tree', 256, 528],
  ]) {
    await h.applet({ pos: [app] });
    await sleep(800);
    const s = await size(title);
    check(s !== null && s[0] === w && s[1] === ht, `${app} is ${w} x ${ht} (${JSON.stringify(s)})`);
  }
  await h.shot({ pos: ['2006-character-skill'] });

  await h.second({ file: 'pk-account.txt', name: 'PkVictim' });
  await h.gm({ pos: ['summon', 'PkVictim'] });
  await sleep(2500);
  if ((await party()).members.length < 2) {
    await menu(/invite/i);
    check(await until(() => h.as2(async () => (await party()).confirmOpen)), 'the partner gets the party invitation');
    await h.as2(() => h.click({ pos: ['WIDC_YES'], flags: { wait: 800 } }).catch(() => h.click({ pos: ['WIDC_OK'], flags: { wait: 800 } })));
  }
  check(await until(async () => (await party()).members.length === 2), 'a party of two');
  await h.applet({ pos: ['APP_PARTY'] });
  await sleep(800);
  const p = await size('Party Info');
  check(p !== null && p[0] === 352 && p[1] === 336, `APP_PARTY is 352 x 336 (${JSON.stringify(p)})`);
  await h.shot({ pos: ['2006-party'] });
  await h.page.keyboard.press('KeyP'); // closes it
  await sleep(600);

  // the messenger: friends (made once; the two test characters stay friends), party, guild, a state
  const messenger = () => h.page.evaluate(() => window.__flyffDebug.features.messenger());
  if (!(await messenger()).friends.some((f) => f.name === 'PkVictim')) {
    await menu(/my list/i);
    check(await until(() => h.as2(async () => (await messenger()).confirmOpen)), 'the partner gets the friend request');
    await h.as2(() => h.click({ pos: ['WIDC_OK'], flags: { wait: 800 } }).catch(() => h.click({ pos: ['WIDC_YES'], flags: { wait: 800 } })));
  }
  check(await until(async () => (await messenger()).friends.some((f) => f.name === 'PkVictim')), 'PkVictim is a friend');
  await h.applet({ pos: ['APP_MESSENGER_EX'] });
  await sleep(1200);
  const m = await size('Messenger');
  check(m !== null && m[0] === 176 && m[1] === 288, `the messenger is 176 x 288 (${JSON.stringify(m)})`);
  await h.shot({ pos: ['2006-msg-friend'] });
  await h.tab({ pos: ['Party'] });
  await sleep(600);
  await h.shot({ pos: ['2006-msg-party'] });
  await h.tab({ pos: ['Guild'] });
  await sleep(600);
  await h.shot({ pos: ['2006-msg-guild'] });
  await h.tab({ pos: ['Friend'] });
  await h.click({ pos: ['WIDC_BUTTON1'], flags: { wait: 600 } });
  await h.shot({ pos: ['2006-msg-state'] });
  await h.page.keyboard.press('Escape');
  await h.page.keyboard.press('KeyE'); // closes it
  await sleep(600);

  await menu(/trade/i);
  check(await until(() => h.as2(async () => (await trade()).requestOpen)), 'the partner gets the trade request');
  await h.as2(() => h.click({ pos: ['WIDC_OK'], flags: { wait: 1500 } }));
  check(await until(async () => (await trade()).active), 'the trade window opens');
  await h.shot({ pos: ['2006-trade'] });
  await h.click({ pos: ['WIDC_CANCEL'], flags: { wait: 500 } }).catch(() => {});
  await h.closeSecond();
  await h.relog(); // the open windows and the "trade canceled" box would take the clicks of the next scenario
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
