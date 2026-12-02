// The privacy rows of V15's Game tab change the SERVER's flags (by its chat commands) and show its answer. Ends with everything accepted.
// The rows of the 2006 window: `options-v6`.
export default async function (h) {
  const settings = () => h.page.evaluate(() => window.__flyffDebug.agent.store('messenger').settings);
  await h.login();
  await h.applet({ pos: ['APP_OPTIONEX'] });
  await h.tab({ pos: ['Game / Audio'] });
  const problems = [];
  const click = async (widc, want) => {
    await h.click({ pos: [widc], flags: { wait: 500 } });
    const s = await settings();
    for (const [k, v] of Object.entries(want)) {
      h.log(`${widc} -> ${k} = ${s[k]}`);
      if (s[k] !== v) problems.push(`${widc}: ${k} is ${s[k]}`);
    }
  };
  for (const [on, off, key] of [
    ['WIDC_RADIO1', 'WIDC_RADIO2', 'trade'],
    ['WIDC_RADIO3', 'WIDC_RADIO4', 'whisper'],
    ['WIDC_RADIO5', 'WIDC_RADIO6', 'party'],
    ['WIDC_MESSENGER_ON', 'WIDC_MESSENGER_OFF', 'messenger'],
  ]) {
    await click(off, { [key]: false });
    if (key !== 'messenger') await click(on, { [key]: true });
  }
  // KEEP-QUIRK: "message alarm off" also allows friend invites (a missing `break` in the original)
  await click('WIDC_RADIO8', { messengerJoin: false, messenger: true });
  const shown = (await h.ui({})).flatMap((x) => x.controls).filter((c) => c.checked).map((c) => c.name);
  for (const w of ['WIDC_RADIO8', 'WIDC_MESSENGER_ON']) if (!shown.includes(w)) problems.push(`${w} is not shown as chosen: ${shown}`);
  await h.shot({ pos: ['options-privacy'] });
  await click('WIDC_RADIO7', { messengerJoin: true });
  if (problems.length) throw new Error(problems.join('; '));
  return 'the privacy rows reach the server';
}
