// Ours, not upstream's: what the Playerbots part of the Play settings page (#210) knows of the settings: their texts, and
// what a change would do. The limits, the defaults and the saved values come from the server, which checks them again.

/** One setting as the server describes it (`bots.fields`). */
export interface BotField {
  readonly key: string;
  readonly least: number | null;
  readonly most: number | null;
  readonly applies: 'now' | 'restart' | 'new_bots';
  readonly default: unknown;
  readonly saved: unknown;
  /** In force now; null while no bots run. */
  readonly running: unknown;
}

/** The `bots` part of `GET /admin/api/ours/play-settings`. */
export interface BotsDoc {
  readonly fields: readonly BotField[];
  /** What is wrong in the file, in the server's words. */
  readonly wrong: readonly string[];
  readonly running: boolean;
  readonly online: number | null;
  /** What becomes of each bot there is, by its number, when new levels and classes are dealt. */
  readonly fates: readonly ('unknown' | 'keeps' | 'again')[];
  /** `reset = true` stands in the file, and the next start with the bots switched on would carry it out. */
  readonly reset_waits: boolean;
}

export const SHARE = 'share_';

interface Text {
  readonly label: string;
  readonly hint: string;
  /** Shown behind its value. */
  readonly unit?: string;
}

/** The settings above the classes, in the order of the page. */
export const BOT_TEXTS: Readonly<Record<string, Text>> = {
  on: { label: 'Playerbots', hint: 'Off: no bots at all. Their characters stay.' },
  count: {
    label: 'How many exist',
    hint: 'A higher number makes new bots. A lower one leaves the last ones out; they keep their characters and come back when you raise it.',
  },
  max_online: {
    label: 'Online at once, at most',
    hint: 'Those nearest to a player come first. 0: no limit.',
  },
  active_radius: {
    label: 'Online within (metres)',
    hint: 'A bot is online while a player is this near to its place. 0: always online.',
  },
  logout_after_s: {
    label: 'Stays online for (seconds)',
    hint: 'How long a bot stays when no player is near any more.',
  },
  level_lowest: {
    label: 'Lowest start level',
    hint: 'Start levels are spread evenly from the lowest to the highest.',
  },
  level_spread: {
    label: 'Highest start level',
    hint: 'The same as the lowest: all start there. Who starts at 60 or above has the second job, from 70 on with a finished set.',
  },
  level_band: {
    label: 'Levels a bot may gain',
    hint: 'It stops growing this many levels above its start level. 0: it never stops.',
  },
};

/** What the bots wear, in the order of the page. */
export const GEAR_TEXTS: Readonly<Record<string, Text>> = {
  costumes: {
    label: 'Costumes',
    hint: 'Worn over the armour, for the look only. Who has one keeps it, also when this is switched off or a number below goes down.',
  },
  costumes_low: {
    label: 'With a costume, below level 30',
    hint: 'So many of the bots of these levels. No number may be above one further down.',
    unit: '%',
  },
  costumes_from: {
    label: 'With a costume, at level 30',
    hint: 'From here it rises evenly to the next one.',
    unit: '%',
  },
  costumes_to: { label: 'With a costume, at level 69', hint: 'The end of the rise.', unit: '%' },
  costumes_high: { label: 'With a costume, from level 70 on', hint: 'Up to level 120.', unit: '%' },
  upgrades: {
    label: 'Upgraded sets',
    hint: 'For the finished sets that bots with a second job have from level 70 on. Off: the same sets without upgrades, elements and cards. A change here makes the bots swap the set they have, piece by piece, and sell the old one.',
  },
  maxed: {
    label: 'Maxed, at level 120',
    hint: 'So many of the bots of level 120 have everything as high as it goes; only with upgraded sets. A change here makes those it is about swap their set too, and sell the old one.',
    unit: '%',
  },
};

/** The chances of a costume, from the lowest levels to the highest: none may be above a later one. */
const COSTUMES = ['costumes_low', 'costumes_from', 'costumes_to', 'costumes_high'] as const;

/** The classes as players call them; the first jobs come at level 15. */
export const CLASS_TEXTS: Readonly<Record<string, Text>> = {
  share_blade: { label: 'Blade', hint: 'Mercenary with a sword or an axe' },
  share_knight: { label: 'Knight', hint: 'Mercenary with a shield' },
  share_ranger: { label: 'Ranger', hint: 'Acrobat with a bow' },
  share_jester: { label: 'Jester', hint: 'Acrobat with a yoyo' },
  share_psykeeper: { label: 'Psykeeper', hint: 'Magician with a wand and a shield' },
  share_elementor: { label: 'Elementor', hint: 'Magician with a staff' },
  share_billposter: { label: 'Billposter', hint: 'Assist with knuckles and a shield' },
  share_ringmaster: { label: 'Ringmaster', hint: 'Assist with a stick' },
  share_full_assist: { label: 'Full Assist', hint: 'Ringmaster too, all for its buffs' },
};

export function textOf(key: string): Text | undefined {
  return BOT_TEXTS[key] ?? GEAR_TEXTS[key] ?? CLASS_TEXTS[key];
}

export const APPLIES: Readonly<Record<BotField['applies'], { label: string; title: string }>> = {
  now: { label: 'at once', title: 'Counts as soon as it is saved, also for bots that are online' },
  restart: { label: 'after a restart', title: 'Counts for all bots from the next server start on' },
  new_bots: {
    label: 'new bots, after a restart',
    title:
      'Counts from the next server start on, for new bots and for those that have never been in the game. Every other bot keeps its class and level',
  },
};

/** What was typed, by key. A key that is missing is as saved. */
export type Draft = Readonly<Record<string, string>>;

/** The value typed for a setting, or why it cannot be one. */
export function parse(field: BotField, text: string): { value: unknown } | { error: string } {
  if (field.least === null || field.most === null) return { value: text === 'true' };
  const n = text.trim() === '' ? NaN : Number(text);
  const whole = field.key !== 'active_radius';
  if (!Number.isFinite(n) || n < field.least || n > field.most || (whole && !Number.isInteger(n)))
    return {
      error: `${whole ? 'A whole number' : 'A number'} from ${String(field.least)} to ${String(field.most)}`,
    };
  return { value: n };
}

export interface Checked {
  /** The values that differ from the saved ones, as the server takes them (`bots.<key>`). */
  readonly changes: Readonly<Record<string, unknown>>;
  readonly errors: Readonly<Record<string, string>>;
  /** Every value as it would be; one with an error as saved. */
  readonly values: Readonly<Record<string, unknown>>;
}

export function check(doc: BotsDoc, draft: Draft): Checked {
  const changes: Record<string, unknown> = {};
  const errors: Record<string, string> = {};
  const values: Record<string, unknown> = {};
  for (const f of doc.fields) {
    values[f.key] = f.saved;
    const text = draft[f.key];
    if (text === undefined) continue;
    const got = parse(f, text);
    if ('error' in got) {
      errors[f.key] = got.error;
      continue;
    }
    values[f.key] = got.value;
    if (got.value !== f.saved) changes[`bots.${f.key}`] = got.value;
  }
  if (Number(values['level_lowest']) > Number(values['level_spread']))
    errors['level_lowest'] = 'Not above the highest start level';
  COSTUMES.forEach((key, i) => {
    const above = COSTUMES.slice(i + 1).find((k) => Number(values[key]) > Number(values[k]));
    if (above !== undefined)
      errors[key] ??= `Not above the ${String(values[above])} % further down`;
  });
  if (shareTotal(values) === 0) errors['shares'] = 'At least one class needs a share above 0';
  return { changes, errors, values };
}

export function shareTotal(values: Readonly<Record<string, unknown>>): number {
  return Object.keys(CLASS_TEXTS).reduce((sum, key) => sum + Number(values[key] ?? 0), 0);
}

/** What the next start makes of the bots when `count` are to exist. */
export function outlook(
  doc: BotsDoc,
  count: number,
): { keeps: number; again: number; made: number; away: number } {
  const known = doc.fates.slice(0, count);
  const keeps = known.filter((f) => f === 'keeps').length;
  const again = known.filter((f) => f === 'again').length;
  const away = doc.fates.slice(count).filter((f) => f !== 'unknown').length;
  return { keeps, again, made: count - keeps - again, away };
}

/** What the page says above the button: what the next start makes of the bots with these values. */
export function nextStart(doc: BotsDoc, values: Readonly<Record<string, unknown>>): string {
  const count = Number(values['count']);
  if (values['on'] !== true) return 'no bots come. All of them keep their characters.';
  if (doc.reset_waits)
    return `all bots there are will be removed, and ${String(count)} new ones made (reset = true in the file).`;
  const { keeps, again, made, away } = outlook(doc, count);
  const more = away > 0 ? ` ${String(away)} more stay away and keep their characters.` : '';
  return `of ${String(count)} bots ${String(keeps)} keep their class and level, ${String(again)} have never been in the game and are dealt a class and level again, and ${String(made)} are new.${more}`;
}

/** What to say once a change is saved. */
export function savedText(after: BotsDoc): string {
  if (waiting(after).length > 0) return 'Playerbots: saved. Part of it waits for a restart';
  return after.running
    ? 'Playerbots: saved, in force now'
    : 'Playerbots: saved. They are off: it counts once they are switched on';
}

/** The saved settings that wait for a restart. */
export function waiting(doc: BotsDoc): string[] {
  const on = doc.fields.find((f) => f.key === 'on')?.saved === true;
  if (!doc.running) return on ? ['on'] : [];
  return doc.fields.filter((f) => f.applies !== 'now' && f.saved !== f.running).map((f) => f.key);
}
