// Character selection and creation of 2006 (v6 profile): the layout, no bank PIN, five hairs and faces, the refusals; then a character is
// created without a PIN and deleted again (on the account of PkVictim ONLY: the main test account also holds the user's own character, so the scenario refuses an account with a
// character it does not know). The PIN at the first bank visit: bot test `v6_bank_pin`.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/pk-account.txt \
//     node tools/agent/harness.mjs scenario create-char-v6
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const txt = readFileSync(resolve('.dev', process.env.FLYFF_AGENT_ACCOUNT_FILE), 'utf8');
  const user = /user:\s*(\S+)/.exec(txt)[1];
  const password = /password:\s*(\S+)/.exec(txt)[1];
  const state = () => h.page.evaluate(() => window.__flyffDebug.state());
  const until = async (f, ms = 20_000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(200)) if (await f()) return true;
    return false;
  };
  const chars = () => h.page.evaluate(() => window.__flyffDebug.session().characters.map((c) => ({ name: c.name, slot: c.slot })));
  /** A clean page at the character selection. */
  const toSelect = async () => {
    await h.page.evaluate(() => sessionStorage.clear());
    await h.page.goto(`${process.env.FLYFF_URL}/index.html?e2e=1`);
    await until(() => h.page.evaluate(() => typeof window.__flyffDebug?.test?.login === 'function'));
    await sleep(1500);
    await h.page.evaluate(([a, p]) => window.__flyffDebug.test.login(a, p, true), [user, password]);
    if (!(await until(async () => (await state()) === 'CharSelect'))) throw new Error(`no character selection: ${await state()}`);
    await sleep(2500);
  };
  const controls = async () => (await h.ui()).flatMap((w) => w.controls);
  const boxOpen = async () => (await h.ui()).some((w) => w.title === 'Message Box');

  await toSelect();
  const before = await chars();
  if (!before.every((c) => c.name === 'PkVictim' || /^Tmp\d+$/.test(c.name)))
    throw new Error('only the account of PkVictim: there is a character here that is not a test one');
  if (before.length > 2) throw new Error('the account has no free slot');
  await h.shot({ pos: ['2006-char-select'] });
  const free = [0, 1, 2].find((s) => !before.some((c) => c.slot === s));
  const frame = await h.page.evaluate(() => {
    const b = [...document.querySelectorAll('.wnd')].find((w) => w.dataset.app && /Select Character/.test(w.textContent)).getBoundingClientRect();
    return { x: b.x, y: b.y };
  });
  await h.page.mouse.click(frame.x + 16 + 170 * free + 80, frame.y + 150);
  await sleep(400);
  await h.click({ pos: ['WIDC_CREATE'], flags: { wait: 1500 } });
  const c = await controls();
  const edits = c.filter((x) => x.input).map((x) => x.name);
  check(edits.length === 1 && edits[0] === 'WIDC_NAME', `one edit field, the name (${edits})`);
  check(!c.some((x) => /PIN/.test(x.text ?? '')), 'no word of a PIN');
  const male = await h.page.evaluate(() => {
    const b = document.querySelector('.ctrl[data-name="WIDC_MALE"]');
    const w = b.closest('.wnd').getBoundingClientRect();
    const r = b.getBoundingClientRect();
    return [Math.round(r.y - w.y), w.width, w.height];
  });
  log('WIDC_MALE top in the window, window size', male);
  await h.shot({ pos: ['2006-char-create'] });
  for (let i = 0; i < 4; i += 1) await h.click({ pos: ['WIDC_HAIRSTYLE_RIGHT'], flags: { wait: 100 } });
  await h.click({ pos: ['WIDC_FACE_LEFT'], flags: { wait: 100 } });
  await h.click({ pos: ['WIDC_MALE'], flags: { wait: 1500 } });
  await h.shot({ pos: ['2006-char-create-male'] });

  const empty = await h.click({ pos: ['WIDC_OK'], flags: { wait: 500 } });
  check(/Enter the Name/.test(JSON.stringify(empty.effects)), `without a name: ${JSON.stringify(empty.effects)}`);
  await h.page.keyboard.press('Enter');
  await sleep(400);
  const name = `Tmp${Date.now() % 100000}`;
  await h.type({ pos: ['WIDC_NAME', name] });
  await h.click({ pos: ['WIDC_OK'], flags: { wait: 2500 } });
  check(await until(async () => (await chars()).some((x) => x.name === name), 5000), `${name} is in the list`);
  check(!(await boxOpen()), 'created without a message');
  await h.shot({ pos: ['2006-char-created'] });

  // away with it
  await h.click({ pos: ['WIDC_DELETE'], flags: { wait: 800 } });
  const field = (await controls()).find((x) => x.input);
  await h.type({ pos: [field.name, password] });
  await h.click({ pos: ['WIDC_OK'], flags: { wait: 2500 } });
  const gone = await until(async () => !(await chars()).some((x) => x.name === name), 5000); // wait for the server's answer
  const after = await chars();
  check(gone && after.length === before.length, `${name} is deleted (${after.map((x) => x.name)})`);
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
