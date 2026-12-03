import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

// The bank of 2006 (v6 profile): the password windows with their January texts ("Password", V15 says "PIN"), the refusals, the bank beside the
// inventory, penya in through the quantity box. A fresh character (made and deleted on PkVictim's account)
// makes its first visit, sets a password, changes it and changes it back. The rules: bot tests `v6_bank_pin`, `v6_bank_quest_items`.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario bank-v6
const PASSWORD = '4321';
const MMI_BANKING = 9;

export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const until = async (fn, ms = 6000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(80)) if (await fn()) return true;
    return false;
  };
  const frame = (app) =>
    h.page.evaluate((id) => {
      const f = document.querySelector(`.wnd[data-app="${id}"]:not([data-visible="false"])`);
      if (!f) return null;
      const r = f.getBoundingClientRect();
      return { size: [f.offsetWidth, f.offsetHeight], at: [r.x, r.y], text: f.innerText.replace(/\s+/g, ' ') };
    }, app);
  const bank = () => h.page.evaluate(() => window.__flyffDebug.features.bank());

  // a fresh character on PkVictim's account: its password is still "0000". VSixTest (game master) stands beside the banker and fetches it.
  await h.login();
  await h.goto({ pos: ['Juria'], flags: {} });
  const id = await h.page.evaluate(() => Object.fromEntries(Object.entries(window.__flyffDebug.ui.catalog()).map(([k, v]) => [k, v.id])));
  const txt = readFileSync(resolve('.dev-v6/pk-account.txt'), 'utf8');
  const user = /user:\s*(\S+)/.exec(txt)[1];
  const password = /password:\s*(\S+)/.exec(txt)[1];
  const name = `Tmp${Date.now() % 100000}`;
  const chars = (page) => page.evaluate(() => window.__flyffDebug.session().characters.map((c) => ({ name: c.name, slot: c.slot })));
  const toSelect = async (page) => {
    await page.evaluate(() => sessionStorage.clear());
    await page.goto(`${process.env.FLYFF_URL}/index.html?e2e=1`);
    await until(() => page.evaluate(() => typeof window.__flyffDebug?.test?.login === 'function'), 30_000);
    await sleep(1500);
    await page.evaluate(([u, p]) => window.__flyffDebug.test.login(u, p, true), [user, password]);
    if (!(await until(async () => (await page.evaluate(() => window.__flyffDebug.state())) === 'CharSelect', 30_000))) throw new Error('no character selection');
    await sleep(2500);
  };
  /** Picks a slot of the character selection. */
  const pick = async (page, slot) => {
    const f = await page.evaluate(() => {
      const w = [...document.querySelectorAll('.wnd')].find((x) => x.dataset.app && /Select Character/.test(x.textContent)).getBoundingClientRect();
      return { x: w.x, y: w.y };
    });
    await page.mouse.click(f.x + 16 + 170 * slot + 80, f.y + 150);
    await sleep(400);
  };
  /** Deletes the `Tmp...` characters (also those of a run that failed). */
  const deleteTmp = async (page) => {
    for (;;) {
      const c = (await chars(page)).find((x) => /^Tmp\d+$/.test(x.name));
      if (!c) return;
      await pick(page, c.slot);
      await h.click({ pos: ['WIDC_DELETE'], flags: { wait: 800 } });
      const field = (await h.ui()).flatMap((w) => w.controls).find((x) => x.input);
      await h.type({ pos: [field.name, password] });
      await h.click({ pos: ['WIDC_OK'], flags: { wait: 2500 } });
      if (!(await until(async () => !(await chars(page)).some((x) => x.name === c.name)))) throw new Error(`${c.name} is not deleted`);
    }
  };
  await h.second({ file: 'pk-account.txt', name: 'PkVictim' });
  await h.as2(async (page) => {
    await toSelect(page);
    const have = await chars(page);
    if (!have.every((c) => c.name === 'PkVictim' || /^Tmp\d+$/.test(c.name))) throw new Error('there is a character here that is not a test one');
    await deleteTmp(page);
    const slot = [1, 2].find((s) => !have.some((c) => c.name === 'PkVictim' && c.slot === s));
    await pick(page, slot);
    await h.newchar({ flags: { name } });
    await page.evaluate((n) => window.__flyffDebug.test.enterWorld(n), slot);
    if (!(await until(async () => (await page.evaluate(() => window.__flyffDebug.state())) === 'InGame', 60_000))) throw new Error('not in the world');
    await h.settle();
  });
  await h.admin('POST', '/admin/api/console', { line: `as ${name} /getgold 1000` });
  await h.gm({ pos: ['summon', name] });
  await h.as2(async (page) => {
    await h.settle();
    await atTheBank(page);
  });
  // away with it
  await h.as2(async (page) => {
    await toSelect(page);
    await deleteTmp(page);
  });
  await h.closeSecond();
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };

  async function atTheBank(page) {
    const npc = (await h.near({ pos: ['Juria'], flags: {} }))[0];
    await page.evaluate(([m, t]) => window.__flyffDebug.features.npcMenuRun(m, t), [MMI_BANKING, npc.id]);
    check(await until(async () => ['setup', 'confirm'].includes((await bank()).phase)), 'the banker answers');
    log('phase', (await bank()).phase);

    const passwordWindow = async (what) => {
      const f = await frame(id.APP_BANK_PASSWORD);
      check(f?.size.join() === '272,208', `${what}: 272 x 208 (${f?.size})`);
      check(/Set\/Change Bank Password/.test(f?.text) && /Old Password/.test(f?.text) && !/PIN/.test(f?.text), `${what}: ${f?.text}`);
      await h.shot({ pos: [`bank-${what}`] });
    };
    const change = async (old, next, again = next) => {
      if (old !== null) await h.type({ pos: ['WIDC_EDIT1', old] });
      await h.type({ pos: ['WIDC_EDIT2', next] });
      await h.type({ pos: ['WIDC_EDIT3', again] });
      await h.click({ pos: ['WIDC_OK'], flags: { app: String(id.APP_BANK_PASSWORD), wait: 800 } });
    };
    const confirm = async (pin) => {
      await h.type({ pos: ['WIDC_EDIT1', pin] });
      await h.click({ pos: ['WIDC_OK'], flags: { app: String(id.APP_CONFIRM_BANK), wait: 800 } });
    };
    const box = async (re, what) => {
      const f = await frame(id.APP_MESSAGEBOX);
      check(re.test(f?.text), `${what}: ${f?.text}`);
      await h.shot({ pos: ['bank-message'] });
      // not Enter: with a modal box open it goes to the chat, in the original too (v5 NeuzMsgProc.cpp:398)
      await page.mouse.click(f.at[0] + f.size[0] / 2, f.at[1] + 112); // its OK button has no WIDC name
      await sleep(400);
    };

    if ((await bank()).phase === 'setup') {
      await passwordWindow('first');
      await change(null, PASSWORD, '1111');
      await box(/New password is different from the password/, 'two different passwords: the January text');
      await change(null, PASSWORD);
    }
    check(await until(async () => (await bank()).phase === 'confirm'), 'the entry');
    const f = await frame(id.APP_CONFIRM_BANK);
    check(f?.size.join() === '272,160', `the entry is 272 x 160 (${f?.size})`);
    check(/Enter Bank Password/.test(f?.text) && !/PIN/.test(f?.text), `the entry: ${f?.text}`);
    await h.shot({ pos: ['bank-entry'] });
    await confirm('12');
    await box(/It should be a number by 4 digits/, 'a short password: the January text');
    // the change and back
    for (const [a, b] of [
      [PASSWORD, '1234'],
      ['1234', PASSWORD],
    ]) {
      await h.click({ pos: ['WIDC_CHANGE_PASS'], flags: { app: String(id.APP_CONFIRM_BANK), wait: 500 } });
      if (a === PASSWORD) await passwordWindow('change');
      await change(a, b);
      check(await until(async () => (await bank()).phase === 'confirm'), 'the password is changed');
    }
    await confirm(PASSWORD);
    check(await until(async () => (await bank()).open), 'the bank is open');
    await sleep(800);
    const b = await frame(id.APP_COMMON_BANK);
    check(b?.size.join() === '528,256', `the bank is 528 x 256 (${b?.size})`);
    check((await bank()).inventoryOpen, 'the inventory opened with it');
    await h.shot({ pos: ['bank-open'] });

    // the coin of the inventory onto the own compartment, 100 penya
    const slot = (await bank()).slot;
    const mid = (sel) =>
      page.evaluate((s) => {
        const r = document.querySelector(s)?.getBoundingClientRect();
        return r ? [r.x + r.width / 2, r.y + r.height / 2] : null;
      }, sel);
    const drag = async (from, to) => {
      await page.mouse.move(...from);
      await page.mouse.down();
      await page.mouse.move((from[0] + to[0]) / 2, (from[1] + to[1]) / 2, { steps: 5 });
      await page.mouse.move(...to, { steps: 5 });
      await page.mouse.up();
      await sleep(500);
    };
    const grid = await mid(`.wnd[data-app="${id.APP_COMMON_BANK}"] .ctrl[data-name="${['WIDC_BANK_0', 'WIDC_BANK_1', 'WIDC_BANK_3'][slot]}"]`);
    const inv = await frame(id.APP_INVENTORY);
    const coin = inv && [inv.at[0] + 84, inv.at[1] + 433]; // WIDC_GOLD, an invisible control over the picture
    if (grid && coin) {
      const before = await bank();
      await drag(coin, grid);
      const q = await frame(id.APP_TRADE_GOLD);
      check(/Move Penya/.test(q?.text) && /How long do you want to move\?/.test(q?.text), `the quantity box: ${q?.text}`);
      await h.shot({ pos: ['bank-quantity'] });
      await h.type({ pos: ['WIDC_EDIT', '100'] });
      await h.click({ pos: ['WIDC_OK'], flags: { app: String(id.APP_TRADE_GOLD), wait: 600 } });
      const after = await bank();
      const d = [after.gold - before.gold, after.compartments[slot].gold - before.compartments[slot].gold];
      check(d.join() === '-100,100', `100 penya went into the bank (${d})`);
      await h.shot({ pos: ['bank-penya'] });
    } else check(false, 'the coin and the grid are on the screen');
  }
}
