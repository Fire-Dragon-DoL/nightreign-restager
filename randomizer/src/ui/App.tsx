import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { decodeChoices, encodeChoices } from '../core/hash.ts';
import { NEXT_SEED_FILE, nextSeedJson } from '../core/nextSeed.ts';
import {
  bossChances,
  type Choices,
  candidates,
  cryptoRng,
  effective,
  type Roll,
  roll,
  weightOf,
} from '../core/roll.ts';
import {
  BOSSES,
  type Boss,
  bossName,
  DEPTHS,
  type Depth,
  EVENTS,
  eventLabel,
  MAPS,
  NIGHTLORDS,
  SEEDS,
} from '../core/seeds.ts';
import { copyText } from '../storage/clipboard.ts';
import { isAbortError, saveJson } from '../storage/save.ts';
import { CheckIcon, CopyIcon } from './icons.tsx';

type Field = Exclude<keyof Choices, 'bosses'>;

interface Option {
  value: string;
  label: string;
}

const YES_NO: Option[] = [
  { value: 'random', label: 'Random' },
  { value: 'yes', label: 'Yes' },
  { value: 'no', label: 'No' },
];

const OPTIONS: Record<Field, Option[]> = {
  depth: [
    { value: 'normal', label: 'Normal (equal chances)' },
    ...DEPTHS.map((d) => ({ value: String(d), label: `Depth ${d}` })),
  ],
  map: [
    { value: 'random', label: 'Random' },
    ...MAPS.map((m) => ({ value: String(m.id), label: m.name })),
  ],
  hiddenMap: YES_NO,
  event: [
    { value: 'random', label: 'Random' },
    { value: 'none', label: 'None' },
    ...EVENTS.map((e) => ({ value: e.kind, label: e.name })),
  ],
};

const LABELS: Record<Field, string> = {
  depth: 'Depth',
  map: 'Map',
  hiddenMap: 'Hidden map',
  event: 'Special event',
};

const FIELDS: Field[] = ['depth', 'map', 'hiddenMap', 'event'];

const PRESETS: { label: string; keep: (b: Boss) => boolean }[] = [
  { label: 'All', keep: () => true },
  { label: 'None', keep: () => false },
  { label: 'Normals', keep: (b) => !b.everdark },
  { label: 'Everdarks', keep: (b) => b.everdark },
];

/** How much of the result the player has chosen to see before the spoiler. */
type Reveal = 'none' | 'nightlord' | 'version';

function parse(field: Field, value: string): Choices[Field] {
  if (value === 'random') return 'random';
  if (field === 'map') return Number(value);
  if (field === 'depth') return value === 'normal' ? 'normal' : (Number(value) as Depth);
  return value as Choices[Field];
}

function nightlordName(id: number): string {
  const n = NIGHTLORDS[id];
  return n ? `${n.name} (${n.title})` : '?';
}

export function App() {
  const [choices, setChoices] = useState<Choices>(() => decodeChoices(window.location.hash));
  const [result, setResult] = useState<Roll | undefined>(() => roll(SEEDS, choices, cryptoRng));
  const [status, setStatus] = useState('');
  const [copied, setCopied] = useState(false);
  const [reveal, setReveal] = useState<Reveal>('none');

  const applied = effective(choices);
  const matching = useMemo(() => candidates(SEEDS, choices).length, [choices]);

  const reroll = useCallback((c: Choices) => {
    setResult(roll(SEEDS, c, cryptoRng));
    setStatus('');
    setCopied(false);
    setReveal('none');
  }, []);

  const update = (next: Choices) => {
    setChoices(next);
    reroll(next);
  };

  // Keep the URL in step so a reload or bookmark brings these choices back.
  const current = useRef('');
  useEffect(() => {
    const hash = encodeChoices(choices);
    current.current = hash;
    if (window.location.hash !== hash) window.history.replaceState(null, '', hash);
  }, [choices]);

  // A different fragment pasted into the address bar applies without a reload.
  useEffect(() => {
    const onHash = () => {
      const next = decodeChoices(window.location.hash);
      if (encodeChoices(next) === current.current) return;
      setChoices(next);
      reroll(next);
    };
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  }, [reroll]);

  const change = (field: Field, value: string) =>
    update({ ...choices, [field]: parse(field, value) } as Choices);

  const setBosses = (keep: (b: Boss) => boolean) =>
    update({ ...choices, bosses: BOSSES.filter(keep).map((b) => b.key) });

  const toggleBoss = (key: string, on: boolean) =>
    setBosses((b) => (b.key === key ? on : choices.bosses.includes(b.key)));

  /** Seeds left for this boss alone with the other choices, to grey out dead ones. */
  const countBoss = (key: string) => candidates(SEEDS, { ...choices, bosses: [key] }).length;
  const chances = useMemo(() => bossChances(SEEDS, choices), [choices]);
  const absent = (b: Boss) => weightOf(b, choices) === 0;

  /** Seeds left if `field` were set to `value`, for the option labels. */
  const countWith = (field: Field, value: string) =>
    candidates(SEEDS, { ...choices, [field]: parse(field, value) } as Choices).length;

  const locked = (field: Field) => field === 'hiddenMap' && applied.hiddenMap !== choices.hiddenMap;

  const renderField = (field: Field) => (
    <label key={field}>
      <span>{LABELS[field]}</span>
      <select
        name={field}
        value={String(applied[field])}
        disabled={locked(field)}
        onChange={(e) => change(field, e.target.value)}
      >
        {OPTIONS[field].map((o) => {
          const n = countWith(field, o.value);
          return (
            <option key={o.value} value={o.value} disabled={n === 0}>
              {o.label}
              {n === 0 ? ' (no seeds)' : ''}
            </option>
          );
        })}
      </select>
      {locked(field) && <small>Great Hollow cannot hide its map.</small>}
    </label>
  );

  const step = () => setReveal(reveal === 'none' ? 'nightlord' : 'version');

  const copy = async () => {
    if (!result) return;
    if (await copyText(result.seed.id)) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } else {
      setStatus('Could not copy: select the seed number and copy it by hand.');
    }
  };

  const save = async () => {
    if (!result) return;
    try {
      const how = await saveJson(nextSeedJson(result), NEXT_SEED_FILE);
      setStatus(
        how === 'saved'
          ? `Saved. Restager uses seed ${result.seed.id} for the next expedition.`
          : `Downloaded ${NEXT_SEED_FILE}: move it into Restager's folder.`,
      );
    } catch (err) {
      if (!isAbortError(err)) setStatus(`Could not save: ${String(err)}`);
    }
  };

  return (
    <main>
      <header>
        <h1>Restager Randomizer</h1>
        <p className="lead">
          Pick what you want, roll a matching seed from the Nightreign Seed Finder, and save it as
          Restager's <code>{NEXT_SEED_FILE}</code>.
        </p>
      </header>

      <section className="choices" aria-label="Choices">
        {renderField('depth')}
        <fieldset className="bosses">
          <legend>
            Bosses to pick from
            {PRESETS.map((p) => (
              <button key={p.label} type="button" onClick={() => setBosses(p.keep)}>
                {p.label}
              </button>
            ))}
          </legend>
          {BOSSES.map((b) => {
            const checked = choices.bosses.includes(b.key);
            const dead = absent(b) || countBoss(b.key) === 0;
            const chance = chances.get(b.key);
            return (
              <label
                key={b.key}
                className={[b.everdark ? 'everdark' : 'normal', dead ? 'dead' : '']
                  .filter(Boolean)
                  .join(' ')}
                style={{ gridRow: b.nightlord + 1 }}
              >
                <input
                  type="checkbox"
                  name="boss"
                  value={b.key}
                  checked={checked}
                  disabled={dead && !checked}
                  onChange={(e) => toggleBoss(b.key, e.target.checked)}
                />
                {bossName(b)}
                {dead && !absent(b) ? ' (no seeds)' : ''}
                {checked && (chance !== undefined || absent(b)) && (
                  <span className="chance" data-testid={`chance-${b.key}`}>
                    {((chance ?? 0) * 100).toFixed(1)}%
                  </span>
                )}
              </label>
            );
          })}
        </fieldset>
        {FIELDS.slice(1).map(renderField)}
        <p className="count" data-testid="matching">
          {choices.bosses.length === 0
            ? 'Select at least one boss.'
            : `${matching} matching seed${matching === 1 ? '' : 's'}`}
        </p>
      </section>

      <section className="result" aria-label="Result">
        {result ? (
          <>
            <div className="seed">
              <span>Seed</span>
              <strong data-testid="seed">{result.seed.id}</strong>
              <button
                type="button"
                className="icon"
                title="Copy seed number"
                aria-label="Copy seed number"
                onClick={copy}
              >
                {copied ? <CheckIcon /> : <CopyIcon />}
              </button>
              <a
                href={`https://nightreign-seed-finder.com/result/${result.seed.id}`}
                target="_blank"
                rel="noreferrer"
              >
                Open on Seed Finder (spoilers)
              </a>
            </div>
            <div className="reveal">
              {reveal !== 'version' && (
                <button type="button" onClick={step}>
                  {reveal === 'none' ? 'Reveal Nightlord' : 'Reveal version'}
                </button>
              )}
              {reveal !== 'none' && (
                <span data-testid="revealed">
                  {nightlordName(result.seed.nightlord)}
                  {reveal === 'version' ? (result.everdark ? ', Everdark' : ', normal') : ''}
                </span>
              )}
            </div>
            <details className="spoiler">
              <summary>Spoiler</summary>
              <dl>
                <dt>Nightlord</dt>
                <dd data-testid="nightlord">
                  {nightlordName(result.seed.nightlord)}
                  {result.everdark ? ', Everdark' : ''}
                </dd>
                <dt>Map</dt>
                <dd data-testid="map">
                  {MAPS[result.seed.map]?.name}
                  {result.hiddenMap ? ', points of interest hidden' : ''}
                </dd>
                <dt>Special event</dt>
                <dd data-testid="event">{eventLabel(result.seed.event)}</dd>
              </dl>
              <pre data-testid="json">{nextSeedJson(result)}</pre>
            </details>
            <div className="actions">
              <button type="button" onClick={() => reroll(choices)}>
                Re-roll
              </button>
              <button type="button" className="primary" onClick={save}>
                Save {NEXT_SEED_FILE}
              </button>
            </div>
            {status && (
              <p className="status" role="status">
                {status}
              </p>
            )}
          </>
        ) : (
          <p className="empty">No seed matches these choices. Change one of them.</p>
        )}
      </section>

      <footer>
        <p>
          Save the file in Restager's folder, next to <code>Restager.dll</code>. The Nightlord is
          never hidden in this mode. Seed data: Nightreign Seed Finder by Artimuz. Restager{' '}
          {__APP_VERSION__}.
        </p>
      </footer>
    </main>
  );
}
