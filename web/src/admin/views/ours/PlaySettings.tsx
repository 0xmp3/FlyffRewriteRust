// Ours, not upstream's: Server -> Play settings (Phase 4a, notes/phase4a-admin.md). The settings a person
// changes between play sessions, without editing flyff.toml: the rates, the repack switches by area, our own switches.
//
// Values and sources come from upstream's `GET /admin/api/config`. A change is stored in <home>/settings.toml (ours.toml for
// our switches) through `PUT /admin/api/ours/play-settings`, which checks it with the server's own loader first. Live keys
// (the rates) also apply at once through upstream's `PUT /admin/api/config/{key}`; the rest apply at the next start.
// Restart: upstream's `POST /admin/api/shutdown {restart}`, offered when a supervisor (our launcher script) runs
// the server.
import { useMemo, useState } from 'react';
import { mutation, rest } from '../../api/rest';
import { runConfirmed } from '../../app/mutate';
import {
  Badge,
  Button,
  ErrorState,
  Select,
  Skeleton,
  Table,
  TextInput,
  type Column,
} from '../../components';
import { useCan } from '../../stores/session';
import { toast } from '../../stores/toasts';
import { useSnapshot } from '../dashboard/useSnapshot';
import type { ConfigResponse, ConfigRow } from '../server/api';
import { displayValue } from '../server/configEdit';
import { BotSettings } from './BotSettings';
import { savedText, waiting, type BotsDoc } from './bots';
import { INIT_ONLY, pageGroups, sameValue } from './groups';
import './ours.css';

/** `GET /admin/api/ours/play-settings`. */
interface StoreDoc {
  readonly settings_file: string;
  readonly ours_file: string;
  readonly settings: Readonly<Record<string, unknown>>;
  /** Each page key's value without the page (flyff.toml, the environment or the default). */
  readonly base?: Readonly<Record<string, unknown>>;
  readonly ours: Readonly<Record<string, Readonly<Record<string, unknown>>>>;
  readonly ours_keys: readonly { readonly key: string; readonly values: readonly string[] }[];
  readonly bots: BotsDoc;
  readonly restart_available: boolean;
  readonly supervisor: string | null;
}

interface StoreChange {
  set?: Record<string, unknown>;
  unset?: string[];
  ours_set?: Readonly<Record<string, unknown>>;
  ours_unset?: string[];
}

const STORE = '/admin/api/ours/play-settings';

function putStore(change: StoreChange): Promise<StoreDoc> {
  return rest.put<StoreDoc>(STORE, mutation(change));
}

/** Waits until the server answers again after a restart, then reloads the page. */
async function reloadWhenBack(): Promise<void> {
  await new Promise((r) => setTimeout(r, 3000));
  for (let i = 0; i < 120; i++) {
    try {
      const res = await fetch('/healthz', { cache: 'no-store' });
      if (res.ok) {
        window.location.reload();
        return;
      }
    } catch {
      // still down
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
}

/** Where the running value comes from, as the page explains it. */
function status(
  row: ConfigRow,
  saved: unknown,
  base: unknown,
): { label: string; tone: 'neutral' | 'accent' | 'ok' | 'warn'; title?: string } {
  const isSaved = saved !== undefined;
  if (row.source === 'env')
    return {
      label: 'environment wins',
      tone: 'warn',
      title: `${row.source_detail ?? ''} overrides this page`,
    };
  if (row.source === 'cli') return { label: 'command line', tone: 'warn' };
  if (isSaved && row.class !== 'live' && !sameValue(saved, row.value))
    return {
      label: 'after restart',
      tone: 'warn',
      title: `saved ${displayValue(saved)}, running ${displayValue(row.value)}`,
    };
  // cleared on the page, still running the old value until the restart
  if (!isSaved && row.class !== 'live' && base !== undefined && !sameValue(base, row.value))
    return {
      label: 'after restart',
      tone: 'warn',
      title: `cleared: ${displayValue(base)} after a restart, running ${displayValue(row.value)}`,
    };
  if (row.source === 'override')
    return isSaved && sameValue(saved, row.value)
      ? { label: 'settings', tone: 'ok' }
      : {
          label: 'GM override',
          tone: 'warn',
          title: 'a runtime override (GM /rates or the Configuration page) wins',
        };
  if (isSaved) return { label: 'settings', tone: 'ok' };
  if (row.source === 'file')
    return {
      label: 'flyff.toml',
      tone: 'neutral',
      ...(row.source_detail ? { title: row.source_detail } : {}),
    };
  if (row.source === 'options') return { label: 'options', tone: 'neutral' };
  return { label: 'default', tone: 'neutral' };
}

function ValueEditor({
  row,
  saved,
  base,
  disabled,
  onSave,
}: {
  readonly row: ConfigRow;
  readonly saved: unknown;
  readonly base: unknown;
  readonly disabled: boolean;
  readonly onSave: (value: unknown) => void;
}) {
  const [text, setText] = useState(saved === undefined ? '' : displayValue(saved));
  if (row.kind === 'bool') {
    const current = saved === undefined ? '' : saved === true ? 'true' : 'false';
    return (
      <Select
        aria-label={`Setting for ${row.key}`}
        value={current}
        disabled={disabled}
        onChange={(e) => {
          const v = e.target.value;
          onSave(v === '' ? undefined : v === 'true');
        }}
      >
        <option value="">{`not set (${base === true ? 'on' : base === false ? 'off' : '?'})`}</option>
        <option value="true">on</option>
        <option value="false">off</option>
      </Select>
    );
  }
  const commit = (): void => {
    const t = text.trim();
    if (t === '') {
      if (saved !== undefined) onSave(undefined);
      return;
    }
    const n = Number(t);
    const value = row.kind === 'int' || row.kind === 'float' ? n : t;
    if ((row.kind === 'int' || row.kind === 'float') && !Number.isFinite(n)) {
      toast.error(new Error(`${row.key}: a number, like 2 or 1.5`));
      return;
    }
    if (saved === undefined || !sameValue(saved, value)) onSave(value);
  };
  return (
    <TextInput
      aria-label={`Setting for ${row.key}`}
      placeholder={`not set (${displayValue(base)})`}
      value={text}
      disabled={disabled}
      onChange={(e) => {
        setText(e.target.value);
      }}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') commit();
      }}
    />
  );
}

/**
 * The last document there was: a snapshot is empty while it loads again after a change, and the page must not go away then,
 * with all that was typed on it and is not saved yet. The second value puts another one in its place.
 */
function useLast<T>(data: T | null): [T | null, (value: T) => void] {
  const [last, setLast] = useState({ seen: data, value: data });
  if (data !== null && data !== last.seen) setLast({ seen: data, value: data });
  return [
    data !== null && data !== last.seen ? data : last.value,
    (value) => {
      setLast((l) => ({ ...l, value }));
    },
  ];
}

export function PlaySettings() {
  const canEdit = useCan('act.server');
  const cfg = useSnapshot(
    (signal) => rest.get<ConfigResponse>('/admin/api/config', { signal }),
    'ours-play-config',
    30_000,
  );
  const store = useSnapshot(
    (signal) => rest.get<StoreDoc>(STORE, { signal }),
    'ours-play-store',
    30_000,
  );
  const [config] = useLast(cfg.data);
  const [doc, setDoc] = useLast(store.data);
  const [busy, setBusy] = useState(false);
  const [restartArmed, setRestartArmed] = useState(false);

  const byKey = useMemo(() => new Map((config?.keys ?? []).map((r) => [r.key, r])), [config]);
  const groups = useMemo(() => pageGroups((config?.keys ?? []).map((r) => r.key)), [config]);

  const failed =
    (cfg.error !== null && cfg.data === null) || (store.error !== null && store.data === null);
  const errorState = failed && (
    <ErrorState
      error={cfg.error ?? store.error}
      onRetry={() => {
        cfg.reload();
        store.reload();
      }}
    />
  );
  if (config === null || doc === null) return errorState || <Skeleton lines={10} />;

  const save = async (row: ConfigRow, value: unknown): Promise<void> => {
    setBusy(true);
    try {
      await putStore(value === undefined ? { unset: [row.key] } : { set: { [row.key]: value } });
      if (row.class === 'live') {
        const path = `/admin/api/config/${encodeURIComponent(row.key)}`;
        if (value !== undefined) await rest.put(path, mutation({ value }));
        else if (row.source === 'override') await rest.delete(path, mutation({}));
      }
      toast.success(
        value === undefined
          ? `${row.key}: back to the default`
          : row.class === 'live'
            ? `${row.key} = ${displayValue(value)}, in force now`
            : `${row.key} = ${displayValue(value)}, in force after a restart`,
      );
    } catch (e) {
      toast.error(e, row.key);
    } finally {
      setBusy(false);
      cfg.reload();
      store.reload();
    }
  };

  const saveOurs = async (key: string, value: string): Promise<void> => {
    setBusy(true);
    try {
      await putStore(value === '' ? { ours_unset: [key] } : { ours_set: { [key]: value } });
      toast.success(`${key}: saved, in force after a restart`);
    } catch (e) {
      toast.error(e, key);
    } finally {
      setBusy(false);
      store.reload();
    }
  };

  const saveBots = async (changes: Readonly<Record<string, unknown>>): Promise<boolean> => {
    setBusy(true);
    try {
      const after = await putStore({ ours_set: changes });
      setDoc(after);
      toast.success(savedText(after.bots));
      return true;
    } catch (e) {
      toast.error(e, 'Playerbots');
      return false;
    } finally {
      setBusy(false);
      store.reload();
    }
  };

  const pendingKeys = groups
    .flatMap((g) => g.keys)
    .map((k) => byKey.get(k))
    .filter(
      (r): r is ConfigRow =>
        r !== undefined &&
        status(r, doc.settings[r.key], doc.base?.[r.key]).label === 'after restart',
    ).length;
  const pending = pendingKeys + waiting(doc.bots).length;

  const restart = (): void => {
    if (!restartArmed) {
      setRestartArmed(true);
      return;
    }
    setRestartArmed(false);
    void runConfirmed({
      title: 'Restart the server',
      message:
        'Everyone online is disconnected; the launcher starts the server again with the saved settings.',
      confirmLabel: 'Restart now',
      danger: true,
      run: () =>
        rest.post<{ countdown_s: number }>('/admin/api/shutdown', {
          countdown_s: 0,
          restart: true,
        }),
      success: 'Restarting; the page reloads when the server is back',
    }).then((o) => {
      if (o.ok) void reloadWhenBack();
    });
  };

  const columns: Column<ConfigRow>[] = [
    {
      id: 'key',
      header: 'Setting',
      cell: (r) => (
        <>
          <code>{r.key.replace(/^(features|rates)\./, '')}</code>
          {INIT_ONLY.has(r.key) && (
            <Badge
              tone="warn"
              title="Recorded in the database when it is created: changing it later refuses to start"
            >
              new world only
            </Badge>
          )}
          <div className="adm-muted adm-small ours-doc" title={r.doc}>
            {r.doc}
          </div>
        </>
      ),
      text: (r) => r.key,
    },
    {
      id: 'running',
      header: 'Running',
      cell: (r) => <span className="adm-mono">{displayValue(r.value)}</span>,
      text: (r) => displayValue(r.value),
      width: '110px',
    },
    {
      id: 'status',
      header: 'From',
      cell: (r) => {
        const s = status(r, doc.settings[r.key], doc.base?.[r.key]);
        return (
          <Badge tone={s.tone} {...(s.title ? { title: s.title } : {})}>
            {s.label}
          </Badge>
        );
      },
      text: (r) => status(r, doc.settings[r.key], doc.base?.[r.key]).label,
      width: '130px',
    },
    {
      id: 'edit',
      header: 'Setting',
      cell: (r) => (
        <ValueEditor
          key={`${r.key}:${JSON.stringify(doc.settings[r.key] ?? null)}`}
          row={r}
          saved={doc.settings[r.key]}
          base={doc.base?.[r.key]}
          disabled={!canEdit || busy}
          onSave={(v) => void save(r, v)}
        />
      ),
      width: '190px',
    },
  ];

  return (
    <div className="adm-stack">
      {errorState}
      <div className="adm-row">
        <p className="adm-muted">
          Saved in <code>{doc.settings_file}</code>. Rates apply at once; everything else at the
          next start.
        </p>
        <span className="adm-spacer" />
        {pending > 0 && <Badge tone="warn">{`${String(pending)} waiting for a restart`}</Badge>}
        {doc.restart_available ? (
          <Button
            variant={restartArmed ? 'danger' : 'secondary'}
            icon="refresh"
            disabled={!canEdit}
            onClick={restart}
          >
            {restartArmed ? 'Click again to restart' : 'Restart the server'}
          </Button>
        ) : (
          <span className="adm-muted adm-small">
            Restart by hand (started without the launcher)
          </span>
        )}
      </div>

      <h3>Our switches</h3>
      <Table
        label="Our switches"
        columns={[
          { id: 'key', header: 'Switch', cell: (o) => <code>{o.key}</code>, text: (o) => o.key },
          {
            id: 'edit',
            header: 'Setting',
            cell: (o) => {
              const [section, name] = o.key.split('.');
              const saved = section && name ? doc.ours[section]?.[name] : undefined;
              return (
                <Select
                  aria-label={`Setting for ${o.key}`}
                  value={typeof saved === 'string' ? saved : ''}
                  disabled={!canEdit || busy}
                  onChange={(e) => void saveOurs(o.key, e.target.value)}
                >
                  <option value="">{`default (${o.values[0] ?? ''})`}</option>
                  {o.values.map((v) => (
                    <option key={v} value={v}>
                      {v}
                    </option>
                  ))}
                </Select>
              );
            },
            width: '190px',
          },
        ]}
        rows={doc.ours_keys}
        rowKey={(o) => o.key}
        emptyTitle="No switches of ours yet"
      />

      <BotSettings doc={doc.bots} disabled={!canEdit || busy} onSave={saveBots} />

      {groups.map((g) => (
        <section key={g.id} className="adm-stack">
          <h3>{g.title}</h3>
          <Table
            label={g.title}
            columns={columns}
            rows={g.keys.map((k) => byKey.get(k)).filter((r): r is ConfigRow => r !== undefined)}
            rowKey={(r) => r.key}
            emptyTitle="Nothing here"
          />
        </section>
      ))}
    </div>
  );
}
