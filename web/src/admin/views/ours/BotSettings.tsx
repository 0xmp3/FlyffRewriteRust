// Ours, not upstream's: the Playerbots part of the Play settings page (#210): `[bots]` of <home>/ours.toml. The values are
// typed first and saved together, because some belong together and because the page says before that what becomes of the bots
// there are. `reset` (it removes all bots) is not on the page.
import { useState } from 'react';
import { Badge, Button, NumberInput, Select, Table, type Column } from '../../components';
import {
  APPLIES,
  BOT_TEXTS,
  CLASS_TEXTS,
  check,
  outlook,
  shareTotal,
  SHARE,
  waiting,
  type BotField,
  type BotsDoc,
  type Draft,
} from './bots';

const show = (v: unknown): string => (typeof v === 'boolean' ? (v ? 'on' : 'off') : String(v));
const bots = (n: number): string => (n === 1 ? '1 bot' : `${String(n)} bots`);

export function BotSettings({
  doc,
  disabled,
  onSave,
}: {
  readonly doc: BotsDoc;
  readonly disabled: boolean;
  /** Saves the values (`bots.<key>`); true when that worked. */
  readonly onSave: (changes: Readonly<Record<string, unknown>>) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState<Draft>({});
  const { changes, errors, values } = check(doc, draft);
  const total = shareTotal(values);
  const count = Number(values['count']);
  const { keeps, again, made, away } = outlook(doc, count);
  const changed = Object.keys(changes).length;
  const wrong = Object.keys(errors).length > 0;
  const late = waiting(doc);

  const editor = (f: BotField) => {
    const text = draft[f.key] ?? String(f.saved);
    const label = (BOT_TEXTS[f.key] ?? CLASS_TEXTS[f.key])?.label ?? f.key;
    const set = (value: string): void => {
      setDraft((d) => ({ ...d, [f.key]: value }));
    };
    return (
      <>
        {f.least === null ? (
          <Select
            aria-label={label}
            value={text}
            disabled={disabled}
            onChange={(e) => {
              set(e.target.value);
            }}
          >
            <option value="true">on</option>
            <option value="false">off</option>
          </Select>
        ) : (
          <NumberInput
            aria-label={label}
            aria-invalid={errors[f.key] !== undefined}
            min={f.least}
            max={f.most ?? undefined}
            value={text}
            disabled={disabled}
            onChange={(e) => {
              set(e.target.value);
            }}
          />
        )}
        {errors[f.key] !== undefined && (
          <div className="adm-field__error" role="alert">
            {errors[f.key]}
          </div>
        )}
      </>
    );
  };

  const name = (f: BotField) => {
    const text = BOT_TEXTS[f.key] ?? CLASS_TEXTS[f.key];
    return (
      <>
        <strong>{text?.label ?? f.key}</strong>
        <div className="adm-muted adm-small ours-hint">{text?.hint}</div>
      </>
    );
  };
  const applies: Column<BotField> = {
    id: 'applies',
    header: 'A change counts',
    cell: (f) => (
      <Badge tone={f.applies === 'now' ? 'ok' : 'neutral'} title={APPLIES[f.applies].title}>
        {APPLIES[f.applies].label}
      </Badge>
    ),
    text: (f) => APPLIES[f.applies].label,
    width: '190px',
  };
  const running: Column<BotField> = {
    id: 'running',
    header: 'Running',
    cell: (f) => (
      <span className="adm-mono">
        {f.key === 'on' ? show(doc.running) : f.running === null ? '–' : show(f.running)}
      </span>
    ),
    width: '90px',
  };
  const edit = (header: string): Column<BotField> => ({
    id: 'edit',
    header,
    cell: editor,
    width: '170px',
  });

  return (
    <section className="adm-stack" aria-label="Playerbots">
      <div className="adm-row">
        <h3>Playerbots</h3>
        <Badge tone={doc.running ? 'ok' : 'neutral'}>
          {doc.running ? `running, ${String(doc.online ?? 0)} online now` : 'not running'}
        </Badge>
        {late.length > 0 && (
          <Badge tone="warn" title={late.join(', ')}>
            {`${String(late.length)} waiting for a restart`}
          </Badge>
        )}
      </div>
      {doc.will_reset && (
        <div className="adm-banner adm-banner--danger" role="alert">
          <code>reset = true</code> is in the file: the next start removes all bots and makes new
          ones. To keep them, set it to <code>false</code> there.
        </div>
      )}
      {doc.wrong.map((w) => (
        <p key={w} className="adm-small">
          <Badge tone="warn">in the file</Badge> {w}
        </p>
      ))}
      <Table
        label="Playerbots"
        columns={[{ id: 'name', header: 'Setting', cell: name }, running, applies, edit('Value')]}
        rows={doc.fields.filter((f) => !f.key.startsWith(SHARE))}
        rowKey={(f) => f.key}
      />
      <Table
        label="Classes of the playerbots"
        columns={[
          { id: 'name', header: 'Class', cell: name },
          running,
          {
            id: 'part',
            header: 'Aim, of all bots',
            cell: (f) => {
              const part = total > 0 ? Number(values[f.key]) / total : 0;
              return `${(100 * part).toFixed(1)} %, about ${String(Math.round(count * part))}`;
            },
            width: '150px',
          },
          applies,
          edit('Share'),
        ]}
        rows={doc.fields.filter((f) => f.key.startsWith(SHARE))}
        rowKey={(f) => f.key}
      />
      <p className="adm-muted adm-small">
        A share is a weight: 24 is twice as many as 12, 0 is none. Each class is spread evenly over
        the levels. Below level 15 every bot is still a Vagrant.
      </p>
      {errors['shares'] !== undefined && (
        <div className="adm-field__error" role="alert">
          {errors['shares']}
        </div>
      )}
      <div className="adm-row ours-outlook">
        <div>
          <strong>{`At the next start, with ${bots(count)}: `}</strong>
          {`${String(keeps)} keep their class and level, ${String(again)} have never been in the game and are dealt a class and level again, ${String(made)} are new.`}
          {away > 0 && ` ${String(away)} more stay away and keep their characters.`}
        </div>
        <span className="adm-spacer" />
        <Button
          variant="secondary"
          disabled={disabled || Object.keys(draft).length === 0}
          onClick={() => {
            setDraft({});
          }}
        >
          Discard
        </Button>
        <Button
          variant="primary"
          disabled={disabled || changed === 0 || wrong}
          onClick={() => {
            void onSave(changes).then((ok) => {
              if (ok) setDraft({});
            });
          }}
        >
          {changed === 0 ? 'Nothing to save' : `Save ${String(changed)} changed`}
        </Button>
      </div>
    </section>
  );
}
