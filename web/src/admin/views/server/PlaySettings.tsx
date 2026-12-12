// Server -> Play settings (a fork addition, session 40; `Documents/Flyff/notes/play-settings.md`): the settings a person changes
// between play sessions (bots, rates, the v6 converter's switches) in one place. Saved to `settings.toml` in the server's home
// (`PUT /admin/api/play-settings`), which the server reads after `flyff.toml`; the rates apply at once, the rest at the next start.
// Each row shows the running value and where it comes from (`GET /admin/api/config`): when a profile's config.env line or a GM
// `/rates` override wins over this page, the row says so (the override can be cleared here).
import { useState } from 'react';
import { mutation, rest } from '../../api/rest';
import {
  Badge,
  Button,
  Checkbox,
  ErrorState,
  NumberInput,
  Select,
  Skeleton,
} from '../../components';
import { toast } from '../../stores/toasts';
import { useSnapshot } from '../dashboard/useSnapshot';
import type { ConfigResponse, ConfigRow } from './api';

/** `GET /admin/api/play-settings`. */
interface PlayResponse {
  readonly file: string;
  readonly settings: Readonly<Record<string, unknown>>;
  readonly restart: boolean;
  readonly converter: readonly {
    readonly key: string;
    readonly kind: string;
    readonly doc: string;
  }[];
}

type Kind = 'int' | 'float' | 'bool' | 'choice';

interface Setting {
  readonly key: string;
  readonly label: string;
  readonly kind: Kind;
  readonly hint?: string;
  /** The values of a `choice`. */
  readonly options?: readonly string[];
}

interface Group {
  readonly title: string;
  readonly settings: readonly Setting[];
  /** Only for the v6 profile (`gameplay.game_version` 6). */
  readonly v6Only?: boolean;
  /** Not for the v6 profile (it has these by its version). */
  readonly notV6?: boolean;
  /** A button that turns every switch of the group on, and one that unsets them all. */
  readonly preset?: string;
  /** A line under the title. */
  readonly note?: string;
  /** The rows are weights: the page shows each one's percent of their sum. */
  readonly weights?: boolean;
}

/** The class weights `bots.share_*` (session 46): each class's share of the bots is its number out of the sum. */
const CLASSES: readonly [string, string][] = [
  ['blade', 'Blade'],
  ['knight', 'Knight'],
  ['ranger', 'Ranger'],
  ['jester', 'Jester'],
  ['psykeeper', 'Psykeeper'],
  ['elementor', 'Elementor'],
  ['billposter', 'Billposter'],
  ['ringmaster', 'Ringmaster'],
  ['full_assist', 'Full Assist'],
];

const GROUPS: readonly Group[] = [
  {
    title: 'Playerbots',
    settings: [
      { key: 'bots.count', label: 'Number of bots', kind: 'int', hint: '0 = no bots' },
      {
        key: 'bots.town_idlers',
        label: 'Town idlers',
        kind: 'int',
        hint: 'bots that live in Flaris, Saint Morning and Darkon instead of hunting; 0 = none',
      },
      {
        key: 'bots.town_buffers',
        label: 'Buff sellers',
        kind: 'int',
        hint: 'Full Assists and Ringmasters of 45-105 in the towns; 0 = none',
      },
      {
        key: 'bots.town_shops',
        label: 'Shop bots',
        kind: 'int',
        hint: 'private stalls in Flaris (48 spots), Saint Morning and Darkon (20 each); 0 = none',
      },
      {
        key: 'bots.active_radius',
        label: 'Active radius (m)',
        kind: 'int',
        hint: 'bots further away are logged out; 0 = all online',
      },
      { key: 'bots.logout_after_s', label: 'Log out after (s)', kind: 'int' },
      {
        key: 'bots.min_level',
        label: 'Start level',
        kind: 'int',
        hint: 'bots below are raised to it; 0 = they level themselves',
      },
      {
        key: 'bots.level_spread',
        label: 'Spread levels up to',
        kind: 'int',
        hint: 'each bot its own start level from 1 to this; 0 = off; reset once to spread old bots',
      },
      {
        key: 'bots.level_band',
        label: 'Level band',
        kind: 'int',
        hint: 'bots gain no EXP this many levels above their home level; in your party they follow your level; 0 = off',
      },
      { key: 'bots.start_gold', label: 'Start penya', kind: 'int' },
      {
        key: 'bots.party_chatter',
        label: 'Party chatter (%)',
        kind: 'int',
        hint: 'how often party bots say "lvl!", "brb pots", "heal pls"...: 0 = never, 100 = rare (as built), up to 500',
      },
      {
        key: 'bots.friend_presence',
        label: 'Bot friends online',
        kind: 'choice',
        options: ['schedule', 'always'],
        hint: 'schedule = each bot friend keeps its own play times (about a quarter online at any hour); always = online whenever you are',
      },
      {
        key: 'features.bot_window',
        label: 'Playerbots window',
        kind: 'bool',
        hint: "the start menu entry and the 'Playerbot' entry of a bot's menu; chat orders and /bot work either way",
      },
      {
        key: 'bots.reset',
        label: 'Reset the bots at every start',
        kind: 'bool',
        hint: 'deletes them; turn it off again after one start',
      },
    ],
  },
  {
    title: 'Playerbot classes',
    note: 'Each class gets its number out of the total (the defaults add up to 100, so they read as percent; 0 = none). At the next start, bots that never logged in are dealt again; bots that played keep their class.',
    weights: true,
    settings: CLASSES.map(([k, label]) => ({
      key: `bots.share_${k}`,
      label,
      kind: 'int' as const,
      ...(k === 'full_assist' ? { hint: 'all INT, never fights; a Ringmaster at 60' } : {}),
    })),
  },
  {
    title: 'Rates',
    settings: [
      { key: 'rates.monster_exp', label: 'Monster EXP', kind: 'float', hint: '1 = the original' },
      { key: 'rates.item_drop', label: 'Item drops', kind: 'float' },
      { key: 'rates.gold_drop', label: 'Penya drops', kind: 'float' },
      {
        key: 'gameplay.vendor_price_cap',
        label: 'Private shop price cap (2006)',
        kind: 'bool',
        hint: "on = a stall price is at most 1000 x the NPC price, as in 2006 (cash-shop goods sell for 4,000 at most); off = no cap: the shop bots' cash shops sell pets and fashion from 25m",
      },
    ],
  },
  {
    title: 'v6 systems',
    notV6: true,
    preset: 'v6 preset',
    note: 'The 2006 rules on this version, each on its own switch (off = V15). The v6 profile has them all by its version.',
    settings: [
      {
        key: 'gameplay.v6_dice',
        label: 'Power-dice upgrades',
        kind: 'bool',
        hint: 'upgrades, element upgrades and piercing with Power Dice 4-12 instead of sun- / moonstones',
      },
      {
        key: 'gameplay.v6_death',
        label: 'Death by level',
        kind: 'bool',
        hint: 'revive with 80..30 % HP by level, no EXP loss up to level 10, the blessing, the EXP box',
      },
      {
        key: 'gameplay.v6_comeback_bonus',
        label: 'Comeback bonus',
        kind: 'bool',
        hint: 'after a death and below 30 % HP: more kill EXP and critical chance',
      },
      {
        key: 'gameplay.v6_buff_recast',
        label: 'Buff recast',
        kind: 'bool',
        hint: 'a buff cast again only renews its time; a higher level does not replace a lower one',
      },
      {
        key: 'gameplay.v6_monster_ai',
        label: 'Monster AI (2006)',
        kind: 'bool',
        hint: 'monsters give up after 20 s, 120 m leash, walk at full speed, can be hit walking home, summon in groups',
      },
      {
        key: 'gameplay.v6_combat',
        label: 'Combat rules (2006)',
        kind: 'bool',
        hint: 'fly-by knock-up on 30 % of criticals, attack mode 5 s, full natural regeneration',
      },
      {
        key: 'gameplay.v6_penya_drop',
        label: 'Penya on the ground',
        kind: 'bool',
        hint: 'drag the purse out of the bag: up to 30 000 penya',
      },
      {
        key: 'gameplay.v6_weather',
        label: 'Weather',
        kind: 'bool',
        hint: 'rain, and snow December to February (V15 has no weather here)',
      },
      {
        key: 'gameplay.v6_bank_quest_items',
        label: 'Bank keeps quest items',
        kind: 'bool',
        hint: "a quest item leaves the bank only into its own character's bag",
      },
      {
        key: 'gameplay.v6_skill_exp',
        label: 'Skill EXP',
        kind: 'bool',
        hint: 'skills level up with use, kills fill PXP first, no skill points; for a job change after it is on',
      },
      {
        key: 'gameplay.v6_collecting',
        label: 'Collecting (2006)',
        kind: 'bool',
        hint: "the catchers spawn again (Flaris, Saint Morning); kill one, wear a 2006 collector (Lui, Bill, Achaben, Tandy, Yuna) and use Collect Supplement on the corpse; beside V15's own collecting",
      },
      {
        key: 'gameplay.v6_durability',
        label: 'Durability',
        kind: 'bool',
        hint: 'weapons and armour wear with every hit and work worse below 75 / 50 % (nothing at 0 %); the smiths Boboko, Bozman, Roocky, Chenbing and Rocbin repair',
      },
    ],
  },
  {
    title: 'Graphics',
    settings: [
      {
        key: 'features.graphics_upgrades',
        label: 'Graphics upgrades',
        kind: 'bool',
        hint: "on = players may turn on the custom upgrades (the options window's Graphics and Tuning tabs); off = both tabs hidden and the 2006 look forced for everyone (exact parity)",
      },
    ],
  },
  {
    title: 'v6 data (applied when the launcher converts at start)',
    v6Only: true,
    settings: [
      {
        key: 'converter.equip_price',
        label: 'Equipment price factor',
        kind: 'float',
        hint: '0.5 = half the 2006 price',
      },
      { key: 'converter.text_fixes', label: 'Typo fixes of the 2006 text', kind: 'bool' },
    ],
  },
];

function show(v: unknown): string {
  if (v === null || v === undefined) return 'unset';
  if (typeof v === 'boolean') return v ? 'on' : 'off';
  if (typeof v === 'number' || typeof v === 'string') return String(v);
  return JSON.stringify(v);
}

function same(a: unknown, b: unknown): boolean {
  if (typeof a === 'number' && typeof b === 'number') return Math.abs(a - b) < 1e-6;
  return show(a) === show(b);
}

/** What wins over this page for a key, in words, or null. */
/** A runtime override (a GM `/rates`, or an old one): this page's own saves of a live key leave one equal to the saved value. */
function isOverride(row: ConfigRow | undefined): boolean {
  return row?.class === 'live' && (row.source === 'override' || row.source === 'options');
}

/** Where the running value comes from, as the page names it: its own live save counts as "settings". */
function sourceOf(row: ConfigRow | undefined, saved: unknown): string {
  if (row === undefined) return '?';
  if (isOverride(row) && saved !== undefined && same(saved, row.value)) return 'settings';
  return row.source;
}

function overruledBy(row: ConfigRow | undefined, saved: unknown): string | null {
  if (!row) return null;
  if (row.source === 'env')
    return `${row.source_detail ?? 'an environment variable'} (the profile's config.env) wins over this page: remove that line`;
  if (row.source === 'cli')
    return `the command line (${row.source_detail ?? ''}) wins over this page`;
  if (isOverride(row) && (saved === undefined || !same(saved, row.value)))
    return 'a runtime override (a GM /rates) wins over this page';
  return null;
}

function SettingRow({
  s,
  saved,
  row,
  onChanged,
}: {
  readonly s: Setting;
  readonly saved: unknown;
  readonly row: ConfigRow | undefined;
  readonly onChanged: () => void;
}) {
  const initial = saved ?? row?.value ?? null;
  const [text, setText] = useState(initial === null ? '' : show(initial));
  const [on, setOn] = useState(initial === true);
  const [busy, setBusy] = useState(false);
  const value: unknown =
    s.kind === 'bool' ? on : s.kind === 'choice' ? text : text.trim() === '' ? null : Number(text);
  const valid =
    s.kind === 'bool' ||
    (s.kind === 'choice' && (s.options ?? []).includes(text)) ||
    (s.kind !== 'choice' &&
      value !== null &&
      Number.isFinite(value) &&
      (s.kind === 'float' || Number.isInteger(value)));
  // changed from what the field showed (the saved value, else the running one)
  const dirty = valid && !same(value, initial);
  const converter = s.key.startsWith('converter.');
  const live = row?.class === 'live';
  const pending =
    !converter && saved !== undefined && row !== undefined && !same(saved, row.value) && !live;
  const over = overruledBy(row, saved);
  const source = sourceOf(row, saved);

  const save = async (): Promise<void> => {
    setBusy(true);
    try {
      await rest.put('/admin/api/play-settings', mutation({ set: { [s.key]: value } }));
      toast.success(
        `${s.label}: saved${live ? ', in force now' : converter ? ', at the next start' : ', at the next restart'}`,
      );
      onChanged();
    } catch (e) {
      toast.error(e, `${s.label} was not saved`);
    } finally {
      setBusy(false);
    }
  };
  const unset = async (): Promise<void> => {
    setBusy(true);
    try {
      await rest.put('/admin/api/play-settings', mutation({ unset: [s.key] }));
      toast.success(`${s.label}: back to the default`);
      onChanged();
    } catch (e) {
      toast.error(e, `${s.label} was not reset`);
    } finally {
      setBusy(false);
    }
  };
  const clearOverride = async (): Promise<void> => {
    setBusy(true);
    try {
      await rest.delete(`/admin/api/config/${encodeURIComponent(s.key)}`, mutation({}));
      toast.success(`${s.label}: the runtime override is gone`);
      onChanged();
    } catch (e) {
      toast.error(e, 'The override was not cleared');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="adm-play__row">
      <div className="adm-play__label">
        <span>{s.label}</span>
        <code className="adm-play__key">{s.key}</code>
        {s.hint !== undefined && <span className="adm-play__hint">{s.hint}</span>}
      </div>
      <div className="adm-play__input">
        {s.kind === 'bool' ? (
          <Checkbox
            label={on ? 'on' : 'off'}
            checked={on}
            onChange={(e) => {
              setOn(e.target.checked);
            }}
            disabled={busy}
          />
        ) : s.kind === 'choice' ? (
          <Select
            value={text}
            onChange={(e) => {
              setText(e.target.value);
            }}
            disabled={busy}
            aria-label={s.label}
          >
            {(s.options ?? []).map((o) => (
              <option key={o} value={o}>
                {o}
              </option>
            ))}
          </Select>
        ) : (
          <NumberInput
            value={text}
            step={s.kind === 'float' ? 0.1 : 1}
            onChange={(e) => {
              setText(e.target.value);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && dirty) void save();
            }}
            disabled={busy}
            aria-label={s.label}
          />
        )}
        <Button onClick={() => void save()} disabled={!dirty || busy}>
          Save
        </Button>
        <Button variant="ghost" onClick={() => void unset()} disabled={saved === undefined || busy}>
          Default
        </Button>
      </div>
      <div className="adm-play__state">
        {converter ? (
          <span className="adm-play__hint">
            {saved === undefined ? 'not set (the 2006 data)' : `saved: ${show(saved)}`}
          </span>
        ) : (
          <>
            <span>running: {show(row?.value)}</span>{' '}
            <Badge
              tone={source === 'settings' ? 'accent' : source === 'default' ? 'neutral' : 'warn'}
            >
              {source}
            </Badge>
            {live && <Badge tone="accent">live</Badge>}
            {pending && <Badge tone="warn">at the next restart</Badge>}
          </>
        )}
        {over !== null && (
          <div className="adm-play__warn">
            {over}
            {isOverride(row) && (
              <Button variant="ghost" onClick={() => void clearOverride()} disabled={busy}>
                Clear override
              </Button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

/** A group's preset (`Group.preset`): every switch of the group on in one save, or all back to their defaults. */
function PresetBar({
  group,
  onChanged,
}: {
  readonly group: Group;
  readonly onChanged: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const keys = group.settings.filter((s) => s.kind === 'bool').map((s) => s.key);
  const run = async (on: boolean): Promise<void> => {
    setBusy(true);
    try {
      await rest.put(
        '/admin/api/play-settings',
        mutation(on ? { set: Object.fromEntries(keys.map((k) => [k, true])) } : { unset: keys }),
      );
      toast.success(
        `${group.preset ?? group.title}: ${on ? 'all on' : 'all back to the default'}, at the next restart`,
      );
      onChanged();
    } catch (e) {
      toast.error(e, `${group.preset ?? group.title} was not saved`);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="adm-play__preset">
      <Button onClick={() => void run(true)} disabled={busy}>
        {group.preset}: all on
      </Button>{' '}
      <Button variant="ghost" onClick={() => void run(false)} disabled={busy}>
        All off (V15)
      </Button>
    </div>
  );
}

/** Waits until the server has gone down and answers again (at most 5 minutes), then reloads the page: the console's session
 * belongs to the old server. */
async function reloadWhenBack(): Promise<void> {
  const answers = async (): Promise<boolean> => {
    try {
      // the health probe needs no session (the old one ends with the old server)
      const r = await fetch('/healthz', { cache: 'no-store' });
      return r.ok;
    } catch {
      return false;
    }
  };
  const sleep = (ms: number): Promise<void> =>
    new Promise((resolve) => {
      setTimeout(resolve, ms);
    });
  const until = Date.now() + 5 * 60_000;
  let wentDown = false;
  while (Date.now() < until) {
    await sleep(1500);
    const up = await answers();
    if (!up) wentDown = true;
    else if (wentDown) {
      window.location.reload();
      return;
    }
  }
}

function RestartBar({
  restart,
  pending,
}: {
  readonly restart: boolean;
  readonly pending: boolean;
}) {
  const [armed, setArmed] = useState(false);
  const [busy, setBusy] = useState(false);
  if (!restart) {
    return (
      <p className="adm-play__hint">
        Changes marked "at the next restart" take effect when you stop the server and start the
        launcher again (this server was not started by a launcher that restarts it).
      </p>
    );
  }
  const go = async (): Promise<void> => {
    setBusy(true);
    try {
      await rest.post('/admin/api/play-settings/restart');
      toast.success(
        'The server restarts: the launcher converts and starts it again. This page reloads when it is back.',
      );
      await reloadWhenBack();
    } catch (e) {
      toast.error(e, 'No restart');
      setBusy(false);
    }
  };
  return (
    <div className="adm-play__restart">
      <Button
        variant={armed ? 'danger' : 'primary'}
        onClick={() => {
          if (armed) void go();
          else setArmed(true);
        }}
        onBlur={() => {
          setArmed(false);
        }}
        disabled={busy}
      >
        {armed ? 'Click again: everyone is logged out' : 'Restart the server'}
      </Button>
      <span className="adm-play__hint">
        {pending ? 'Some changes wait for a restart.' : 'Everything saved is in force.'} The
        launcher converts the v6 data again and starts the server; the web client stays open.
      </span>
    </div>
  );
}

/** The weights' sum and each one's percent, from the saved values (else the running ones). */
function WeightSummary({
  settings,
  play,
  rows,
}: {
  readonly settings: readonly Setting[];
  readonly play: PlayResponse;
  readonly rows: ReadonlyMap<string, ConfigRow>;
}) {
  const values = settings.map((s) => {
    const v = play.settings[s.key] ?? rows.get(s.key)?.value;
    return typeof v === 'number' ? v : 0;
  });
  const total = values.reduce((a, b) => a + b, 0);
  if (total === 0)
    return <p className="adm-play__warn">All zero: the bots are dealt by the defaults.</p>;
  const parts = settings.map(
    (s, i) => `${s.label} ${((100 * (values[i] ?? 0)) / total).toFixed(1).replace(/\.0$/, '')} %`,
  );
  return (
    <p className="adm-play__hint">
      Total {total}: {parts.join(', ')}
    </p>
  );
}

export function PlaySettings() {
  const snap = useSnapshot(
    async (signal) => {
      const [config, play] = await Promise.all([
        rest.get<ConfigResponse>('/admin/api/config', { signal }),
        rest.get<PlayResponse>('/admin/api/play-settings', { signal }),
      ]);
      return { config, play };
    },
    'play-settings',
    30_000,
  );
  if (snap.error !== null && snap.data === null)
    return <ErrorState error={snap.error} onRetry={snap.reload} />;
  if (snap.data === null) return <Skeleton lines={8} />;
  const { config, play } = snap.data;
  const rows = new Map(config.keys.map((r) => [r.key, r]));
  const v6 = rows.get('gameplay.game_version')?.value === 6;
  const pending = GROUPS.flatMap((g) => g.settings).some((s) => {
    const saved = play.settings[s.key];
    const row = rows.get(s.key);
    return (
      !s.key.startsWith('converter.') &&
      saved !== undefined &&
      row !== undefined &&
      row.class !== 'live' &&
      !same(saved, row.value)
    );
  });
  return (
    <div className="adm-play">
      <p className="adm-play__hint">
        Saved to <code>{play.file}</code> (yours, not in git; read after flyff.toml). Rates apply at
        once; the rest at the next start.
      </p>
      <RestartBar restart={play.restart} pending={pending} />
      {GROUPS.filter((g) => (v6 || g.v6Only !== true) && !(v6 && g.notV6 === true)).map((g) => (
        <section key={g.title} className="adm-play__group">
          <h3>{g.title}</h3>
          {g.note !== undefined && <p className="adm-play__hint">{g.note}</p>}
          {g.preset !== undefined && <PresetBar group={g} onChanged={snap.reload} />}
          {g.weights === true && <WeightSummary settings={g.settings} play={play} rows={rows} />}
          {g.settings.map((s) => (
            <SettingRow
              key={`${s.key}|${show(play.settings[s.key])}|${show(rows.get(s.key)?.value)}|${rows.get(s.key)?.source ?? ''}`}
              s={s}
              saved={play.settings[s.key]}
              row={rows.get(s.key)}
              onChanged={snap.reload}
            />
          ))}
        </section>
      ))}
    </div>
  );
}
