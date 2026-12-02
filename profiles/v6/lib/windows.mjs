// The 2006 window layouts inside V15's resdata.inc: V15's file stays the base (the web client is built for its windows), and the
// windows whose client class knows the 2006 layout take v6's block.
//
// `as`: the window id the block is written under. The client opens V15's successor of some windows (APP_STATUS1 for APP_STATUS...);
// the 2006 layout takes that id, so the hotkeys, the start menu and the stored taskbar icons stay the same in both versions.

/** v6 window -> the id it is written under. */
export const V6_WINDOWS = new Map([
  ['APP_LOGIN', 'APP_LOGIN'],
  ['APP_STATUS', 'APP_STATUS1'],
  ['APP_SKILL', 'APP_SKILL3'],
  ['APP_CHARACTER', 'APP_CHARACTER3'],
  ['APP_PARTY', 'APP_PARTY'],
  ['APP_TRADE', 'APP_TRADE'],
  ['APP_MESSENGER', 'APP_MESSENGER_EX'], // not v6's APP_MESSENGER_EX: the stills have the "?" button and the arrow at x 44
  ['APP_COMMUNICATION_CHAT', 'APP_COMMUNICATION_CHAT'],
  ['APP_QUEST', 'APP_QUEST_EX_LIST'],
]);

/** The UI art the 2006 client has and V15 changed or dropped: [folder under Theme/, file]. Both go to the flat `Theme/`. */
export const V6_ART = [
  ['English', 'screen.bmp'], // the login background of the USA client
  ['English', 'WndAboutFlyff.tga'],
  ['English', 'WndCharacter1.tga'], // the character panes with their labels painted in
  ['English', 'WndCharacter2.tga'],
  ['English', 'WndPVP.tga'],
  ['Default', 'WndTrade.tga'], // narrower penya fields
  ['Default', 'ButtChatTroupe.BMP'], // "Troupe", the old word for the party
];

/** [start, end) of the block of `app` in a resdata.inc text ('\n' line ends). */
function blockOf(text, app) {
  const start = text.search(new RegExp(`^${app}[ \t]+"`, 'm'));
  if (start < 0) throw new Error(`resdata.inc: no ${app}`);
  const next = text.slice(start + 1).search(/^APP_\w+[ \t]+"/m);
  return [start, next < 0 ? text.length : start + 1 + next];
}

/**
 * V15's resdata.inc with the v6 blocks of `V6_WINDOWS`. `defined(name)` tells whether V15's ResData.h has a control id. `rewrite`
 * turns the inline language blocks into string keys (`rewriteBlocks`).
 */
export function mergeWindows(v15, v6, defined, rewrite) {
  let out = v15;
  for (const [app, as] of V6_WINDOWS) {
    const [s, e] = blockOf(v6, app);
    const block = rewrite(v6.slice(s, e).replace(app, as));
    const unknown = [...block.matchAll(/^\s*WTYPE_\w+\s+(\w+)/gm)].map((m) => m[1]).filter((n) => !defined(n));
    if (unknown.length) throw new Error(`resdata.inc ${app}: V15's ResData.h lacks ${unknown.join(', ')}`);
    const [ds, de] = blockOf(out, as);
    out = out.slice(0, ds) + block.trimEnd() + '\n' + out.slice(de);
  }
  return out;
}
