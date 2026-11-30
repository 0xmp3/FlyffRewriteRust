// A stat set with a GM command survives logging out and in again (the server saved it, not only the client store).
//   node tools/agent/harness.mjs scenario stat-persists-relog [str|sta|dex|int] [value]
export default async function (h, { pos }) {
  const stat = pos[0] ?? 'sta';
  const value = Number(pos[1] ?? 20 + Math.floor(Math.random() * 60));

  await h.login();
  const before = (await h.state()).stats.base;
  h.log('before', before);

  const reply = await h.gm({ pos: ['stat', stat, String(value)] });
  h.log('gm', reply);
  const after = (await h.state()).stats.base;
  if (after[stat] !== value) throw new Error(`client shows ${stat}=${after[stat]} after /stat, expected ${value}`);

  // the save happens on logout/periodically: a fresh page and login reads the character back from the server
  await h.relog();
  const reloaded = (await h.state()).stats.base;
  h.log('after relog', reloaded);
  if (reloaded[stat] !== value) throw new Error(`${stat}=${reloaded[stat]} after relog, expected ${value}`);
  return { stat, value, before: before[stat], afterRelog: reloaded[stat] };
}
