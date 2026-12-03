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
  ['APP_CREATE_CHAR', 'APP_CREATE_CHAR'],
  ['APP_GUILD', 'APP_GUILD'],
  ['APP_GUILD_TABINFO', 'APP_GUILD_TABINFO'],
  ['APP_GUILD_TABMEMBER', 'APP_GUILD_TABMEMBER'],
  ['APP_GUILD_TABAPPELLATION', 'APP_GUILD_TABAPPELLATION'],
  ['APP_GUILD_TABGUILDWAR', 'APP_GUILD_TABGUILDWAR'],
  ['APP_GUILDNAME', 'APP_GUILDNAME'],
  ['APP_GUILD_INVATE', 'APP_GUILD_INVATE'],
  ['APP_GUILD_SETLOGO', 'APP_GUILD_SETLOGO'],
  ['APP_GUILD_BANK', 'APP_GUILD_BANK'],
  ['APP_GUILD_MERIT', 'APP_GUILD_MERIT1'], // with the PXP box, which V15's window dropped
  // the bank itself (APP_COMMON_BANK) is the same in both; these three differ in their texts ("Password", V15: "PIN")
  ['APP_CONFIRM_BANK', 'APP_CONFIRM_BANK'],
  ['APP_BANK_PASSWORD', 'APP_BANK_PASSWORD'],
  ['APP_TRADE_GOLD', 'APP_TRADE_GOLD'], // the quantity box
  ['APP_PIERCING', 'APP_PIERCING'],
  // the shop itself (APP_VENDOREX) is the same in both. The art of the two is V15's: January's has the Korean title painted in, else the same pixels
  ['APP_VENDOREX_SELL', 'APP_VENDOREX_SELL'],
  ['APP_VENDOREX_BUY', 'APP_VENDOREX_BUY'],
  ['APP_VENDOREX_CHAT', 'APP_VENDOREX_CHAT'],
  ['APP_HELPER_HELP', 'APP_HELPER_HELP'],
  ['APP_HELPER_FAQ', 'APP_HELPER_FAQ'],
  ['APP_HELPER_TIP', 'APP_HELPER_TIP'],
  // dialogs of the same shape, or nearly, with other texts; only those whose January texts are complete
  ['APP_DIALOG', 'APP_DIALOG_EX'], // the conversation with an NPC; its art (WndDialog.tga) is the same file in V15
  ['APP_SHOPEX', 'APP_SHOPEX'],
  ['APP_BEAUTY_SHOP', 'APP_BEAUTY_SHOP_EX'],
  ['APP_CONFIRM_BUYEX', 'APP_CONFIRM_BUYEX'],
  ['APP_CONFIRM_SELL', 'APP_CONFIRM_SELL'],
  ['APP_CONFIRM_TRADE', 'APP_CONFIRM_TRADE'],
  ['APP_TRADE_CONFIRM', 'APP_TRADE_CONFIRM'],
  ['APP_DROP_ITEM', 'APP_DROP_ITEM'],
  ['APP_DROP_CONFIRM', 'APP_DROP_CONFIRM'],
  ['APP_PARTYLEAVE_CONFIRM', 'APP_PARTYLEAVE_CONFIRM'],
  ['APP_FRIEND_CONFIRM', 'APP_FRIEND_CONFIRM'],
  ['APP_ADDFRIEND', 'APP_ADDFRIEND'],
  ['APP_DUEL_CONFIRM', 'APP_DUEL_CONFIRM'],
  ['APP_CHAT_FILTER', 'APP_CHAT_FILTER'],
  ['APP_CHANGEFACE', 'APP_CHANGEFACE'],
  ['APP_GUILD_NOTICE', 'APP_GUILD_NOTICE'],
  ['APP_GUILD_DISMISS', 'APP_GUILD_DISMISS'],
  ['APP_GUILD_PAYCONFIRM', 'APP_GUILD_PAYCONFIRM'],
  ['APP_GUILD_WAR', 'APP_GUILD_WAR'],
  ['APP_GUILD_WARGIVEUP', 'APP_GUILD_WARGIVEUP'],
  ['APP_GUILD_WARPEACE', 'APP_GUILD_WARPEACE'],
  ['APP_GUILD_WARPEACECONFIRM', 'APP_GUILD_WARPEACECONFIRM'],
  ['APP_GUILD_WARREQUEST', 'APP_GUILD_WARREQUEST'],
  ['APP_RANK_GUILD', 'APP_RANK_GUILD'],
  ['APP_RANK_GUILDTABBEST', 'APP_RANK_GUILDTABBEST'],
  ['APP_RANK_GUILDTABUNITED', 'APP_RANK_GUILDTABUNITED'],
  ['APP_RANK_GUILDTABPENYA', 'APP_RANK_GUILDTABPENYA'],
  ['APP_RANK_WAR', 'APP_RANK_WAR'],
  ['APP_RANK_WARTABWIN', 'APP_RANK_WARTABWIN'],
  ['APP_RANK_WARTABLOSE', 'APP_RANK_WARTABLOSE'],
  ['APP_RANK_WARTABGIVEUP', 'APP_RANK_WARTABGIVEUP'],
  ['APP_RANK_INFO', 'APP_RANK_INFO'],
  ['APP_RANK_INFOTABLEVEL', 'APP_RANK_INFOTABLEVEL'],
  ['APP_RANK_INFOTABPLAYTIME', 'APP_RANK_INFOTABPLAYTIME'],
  ['APP_OPTIONEX', 'APP_OPTIONEX'],
  ['APP_OPTEX_AV', 'APP_OPTEX_AV'],
  ['APP_OPTEX_ETC', 'APP_OPTEX_ETC'],
  ['APP_OPTEX_GAME', 'APP_OPTEX_GAME'],
]);

/** Control ids of the 2006 windows that V15's ResData.h lacks: V15's id for the same control. */
const V15_IDS = { WIDC_MOUSE_HIGH: 'WIDC_MSHIGH', WIDC_MOUSE_MID: 'WIDC_MSMID', WIDC_MOUSE_LOW: 'WIDC_MSLOW' };

/**
 * Controls whose English text is empty in the January 2006 file (the Korean and Taiwanese ones are there): [title, tooltip], V15's
 * English for the same control of the same window where it fits. The key '' is the window itself.
 */
const V15_ENGLISH = {
  APP_PIERCING: {
    '': ['Piercing', ''],
    WIDC_STATIC1: ['Item', ''],
    WIDC_STATIC2: ['Material', ''], // translated ("refining material"); V15's "Moonstone" came with v8, v6 takes Power Dice 8 / 10
    WIDC_STATIC3: ['Gprotect', ''], // V15: "Gprotect ->", whose arrow the 2006 box cuts off
    WIDC_STATIC8: ['Price :', ''], // translated; V15 has a coin here
    WIDC_STATIC4: ['Item Piercing', ''], // January's own English of the same Korean text (TID_MMI_PIERCING)
  },
  APP_OPTEX_GAME: {
    WIDC_STATIC8: ['Auto P.K. Mode', ''],
    WIDC_STATIC9: ['PvP request approval', ''],
    WIDC_STATIC10: ['Exploring', ''],
    WIDC_AUTOPK_ON: ['ON', 'Without force attack, normal attack can damage users'],
    WIDC_AUTOPK_OFF: ['OFF', 'Damage users with force attack using CTRL'],
    WIDC_ACCEPTPVP_ON: ['ON', 'Take PvP request'],
    WIDC_ACCEPTPVP_OFF: ['OFF', 'Do not take PvP request'],
    WIDC_RADIO12: ['Approve', ''],
    WIDC_RADIO13: ['Refuse', ''],
  },
};

/** Controls V15's ResData.h does not know and nothing draws: an empty picture for a cash shop banner. */
const DROPPED = { APP_PIERCING: ['WIDC_COMMER_BANNER3'] };

/** Placeholders of a 3-D picture that v6 writes as statics: the client finds its canvases by `WTYPE_CUSTOM`, as V15 has them. */
const CANVASES = { APP_BEAUTY_SHOP: ['WIDC_CUSTOM5', 'WIDC_CUSTOM6'] };

/** The block of `app` with the tables above applied. */
function adapt(app, block) {
  let out = block.replace(/\bWIDC_MOUSE_(?:HIGH|MID|LOW)\b/g, (id) => V15_IDS[id]);
  if (app === 'APP_BEAUTY_SHOP') {
    // "Total Price :" is wider in our font than its 60 px: up to the field
    const wide = out.replace(/(WTYPE_STATIC WIDC_STATIC7 "" \S+ 218 278) 278 /, '$1 292 ');
    if (wide === out) throw new Error('resdata.inc APP_BEAUTY_SHOP: the total caption has changed');
    out = wide;
  }
  for (const id of CANVASES[app] ?? []) {
    if (!out.includes(`WTYPE_STATIC ${id} `)) throw new Error(`resdata.inc ${app}: no static ${id}`);
    out = out.replace(`WTYPE_STATIC ${id} `, `WTYPE_CUSTOM ${id} `);
  }
  for (const id of DROPPED[app] ?? []) {
    // the control's line and its two `{ ... }` groups (title, tooltip)
    const cut = out.replace(new RegExp(`^[ \\t]*WTYPE_\\w+ +${id}\\b[^\\n]*\\n(?:\\s*\\{[^}]*\\}){2}[ \\t]*\\n`, 'm'), '');
    if (cut === out) throw new Error(`resdata.inc ${app}: no ${id}`);
    out = cut;
  }
  for (const [id, texts] of Object.entries(V15_ENGLISH[app] ?? {})) {
    const at = id === '' ? 0 : out.search(new RegExp(`WTYPE_\\w+ +${id}\\b`));
    if (at < 0) throw new Error(`resdata.inc ${app}: no ${id}`);
    let n = 0;
    out = out.slice(0, at) + out.slice(at).replace(/LANG_ENG[ \t]*(.*)/g, (all, text) => {
      const t = texts[n++];
      if (t === undefined) return all;
      if (text.trim()) throw new Error(`resdata.inc ${app} ${id}: has an English text`);
      return `LANG_ENG ${t}`;
    });
  }
  return out;
}

/** The UI art the 2006 client has and V15 changed or dropped: [folder under Theme/, file]. Both go to the flat `Theme/`. */
export const V6_ART = [
  ['English', 'screen.bmp'], // the login background of the USA client
  ['English', 'WndAboutFlyff.tga'],
  ['English', 'WndCharacter1.tga'], // the character panes with their labels painted in
  ['English', 'WndCharacter2.tga'],
  ['English', 'WndPVP.tga'],
  ['Default', 'WndTrade.tga'], // narrower penya fields
  ['Default', 'WndGuildBank.tga'], // no slot grid painted in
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
    const block = rewrite(adapt(app, v6.slice(s, e)).replace(app, as));
    const unknown = [...block.matchAll(/^\s*WTYPE_\w+\s+(\w+)/gm)].map((m) => m[1]).filter((n) => !defined(n));
    if (unknown.length) throw new Error(`resdata.inc ${app}: V15's ResData.h lacks ${unknown.join(', ')}`);
    const [ds, de] = blockOf(out, as);
    out = out.slice(0, ds) + block.trimEnd() + '\n' + out.slice(de);
  }
  return out;
}
