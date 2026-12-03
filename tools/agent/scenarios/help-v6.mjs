// The help windows of the start menu (Help, FAQ, Tip) and the quest marks over the NPCs (v6 profile; the windows on V15 too: sizes differ).
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario help-v6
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
  await h.relog();
  const early = await h.page.evaluate(() => globalThis.__flyffDebug.ui.catalog().APP_HELPER_HELP !== undefined && /:5174/.test(location.href));
  const id = await h.page.evaluate(() => Object.fromEntries(Object.entries(globalThis.__flyffDebug.ui.catalog()).map(([k, v]) => [k, v.id])));
  const size = early ? '496,352' : '560,368';

  await h.applet({ pos: ['APP_HELPER_HELP'] });
  check(await until(async () => ((await frame(id.APP_HELPER_HELP))?.text.length ?? 0) > 20), 'the help tree is filled');
  let f = await frame(id.APP_HELPER_HELP);
  check(f.size.join() === size, `the help is ${size} (${f.size}): ${f.text.slice(0, 300)}`);
  // a click on the third line
  await h.page.mouse.click(f.at[0] + 60, f.at[1] + 24 + 8 + 8 + 15 * 1 + 4);
  await sleep(500);
  const topic = await frame(id.APP_HELPER_HELP);
  // V15's own data has no topic of this name (59 of its 296 entries), as in the original
  if (early) check(topic.text.length > f.text.length + 60, `a topic is shown: ${topic.text.slice(f.text.length - 40, f.text.length + 160)}`);
  await h.shot({ pos: ['help-help'] });
  await h.page.keyboard.press('Escape');
  await sleep(400); // else Escape closes the next window

  await h.applet({ pos: ['APP_HELPER_FAQ'] });
  check(await until(async () => /Q\./.test((await frame(id.APP_HELPER_FAQ))?.text ?? '')), 'the questions are listed');
  f = await frame(id.APP_HELPER_FAQ);
  check(!/[가-힣]/.test(f.text), 'no Korean in the questions');
  check(f.size.join() === size, `the FAQ is ${size} (${f.size})`);
  await h.page.mouse.click(f.at[0] + 60, f.at[1] + 24 + 8 + 8 + 4);
  await sleep(500);
  const answer = await frame(id.APP_HELPER_FAQ);
  check(answer.text.length > f.text.length + 30, 'the answer is shown');
  await h.shot({ pos: ['help-faq'] });
  await h.page.keyboard.press('Escape');
  await sleep(400); // else Escape closes the next window

  await h.applet({ pos: ['APP_HELPER_TIP'] });
  check(await until(async () => ((await frame(id.APP_HELPER_TIP))?.text.length ?? 0) > 60), 'a tip is shown');
  const first = (await frame(id.APP_HELPER_TIP)).text;
  await h.click({ pos: ['WIDC_NEXT'], flags: { app: String(id.APP_HELPER_TIP), wait: 300 } });
  check((await frame(id.APP_HELPER_TIP)).text !== first, 'Next shows another one');
  await h.shot({ pos: ['help-tip'] });
  await h.click({ pos: ['WIDC_CLOSE'], flags: { app: String(id.APP_HELPER_TIP), wait: 300 } });
  check((await frame(id.APP_HELPER_TIP)) === null, 'Close closes');

  if (early) {
    // the marks, for the eye: Heron on Kebaras and the centre of Flaris
    await h.goto({ pos: ['Heron'], flags: {} });
    await h.settle();
    await sleep(1500);
    await h.shot({ pos: ['quest-mark-heron'] });
    const self = await h.page.evaluate(() => globalThis.__flyffDebug.agent.store('self'));
    check(self.exp === 0 || self.expPercentX100 > 0, `the EXP bar survives the change of world (${self.exp}: ${self.expPercentX100})`);
    await h.goto({ pos: ['Juria'], flags: {} });
    await h.settle();
    await sleep(1500);
    await h.shot({ pos: ['quest-mark-flaris'] });
  }
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
