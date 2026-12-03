// The tooltip of the character selection, both versions: the name in colour (no markup letters), the four stats by the version's names.
// It only looks: no character is entered or changed.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const STATS = { early: ['STR', 'STA', 'DEX', 'INT'], later: ['Strength', 'Stamina', 'Dexterity', 'Intelligence'] };

export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const txt = readFileSync(resolve('.dev', process.env.FLYFF_AGENT_ACCOUNT_FILE ?? 'agent-account.txt'), 'utf8');
  const user = /user:\s*(\S+)/.exec(txt)[1];
  const password = /password:\s*(\S+)/.exec(txt)[1];
  const until = async (f, ms = 30_000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(200)) if (await f()) return true;
    return false;
  };
  await h.page.evaluate(() => sessionStorage.clear());
  await h.page.goto(`${process.env.FLYFF_URL ?? 'http://127.0.0.1:5173'}/index.html?e2e=1`);
  await until(() => h.page.evaluate(() => typeof window.__flyffDebug?.test?.login === 'function'));
  await sleep(1500);
  await h.page.evaluate(([a, p]) => window.__flyffDebug.test.login(a, p, true), [user, password]);
  if (!(await until(() => h.page.evaluate(() => window.__flyffDebug.state() === 'CharSelect')))) throw new Error('no character selection');
  await sleep(3000);
  const c = await h.page.evaluate(() => window.__flyffDebug.session().characters.map((x) => ({ name: x.name, slot: x.slot }))[0]);
  const frame = await h.page.evaluate(() => {
    const b = [...document.querySelectorAll('.wnd')].find((w) => w.dataset.app && /Select Character/.test(w.textContent)).getBoundingClientRect();
    return { x: b.x, y: b.y };
  });
  await h.page.mouse.move(frame.x + 16 + 170 * c.slot + 70, frame.y + 140);
  await h.page.mouse.move(frame.x + 16 + 170 * c.slot + 80, frame.y + 150);
  await sleep(1200);
  const tip = await h.page.evaluate(() => document.querySelector('[data-testid="tooltip"]')?.innerText ?? '');
  log('tooltip', tip);
  await h.shot({ pos: ['select-tooltip'] });
  check(tip.includes(c.name), `the tooltip names ${c.name}`);
  check(!tip.includes('#'), 'no markup letters');
  const early = /v6/.test(process.env.FLYFF_AGENT_ACCOUNT_FILE ?? '');
  for (const s of STATS[early ? 'early' : 'later']) check(tip.includes(`\n${s} : `), `a line "${s}"`);
  return { verdict: problems.length ? 'problems' : 'pass', problems };
}
