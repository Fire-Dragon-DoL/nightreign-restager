import { useCallback, useMemo, useState } from 'react';
import { NEXT_SEED_FILE, nextSeedJson } from '../core/nextSeed.ts';
import {
  type Choices,
  candidates,
  cryptoRng,
  DEFAULT_CHOICES,
  effective,
  type Roll,
  roll,
} from '../core/roll.ts';
import { eventLabel, MAPS, NIGHTLORDS, SEEDS } from '../core/seeds.ts';
import { copyText } from '../storage/clipboard.ts';
import { isAbortError, saveJson } from '../storage/save.ts';
import { CheckIcon, CopyIcon } from './icons.tsx';

type Field = keyof Choices;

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
  nightlord: [
    { value: 'random', label: 'Random' },
    ...NIGHTLORDS.map((n) => ({ value: String(n.id), label: `${n.name} (${n.title})` })),
  ],
  everdark: [
    { value: 'random', label: 'Random' },
    { value: 'normal', label: 'Normal' },
    { value: 'everdark', label: 'Everdark' },
  ],
  map: [
    { value: 'random', label: 'Random' },
    ...MAPS.map((m) => ({ value: String(m.id), label: m.name })),
  ],
  hiddenMap: YES_NO,
  raid: YES_NO,
};

const LABELS: Record<Field, string> = {
  nightlord: 'Nightlord',
  everdark: 'Version',
  map: 'Map',
  hiddenMap: 'Hidden map',
  raid: 'Raid',
};

const FIELDS: Field[] = ['nightlord', 'everdark', 'map', 'hiddenMap', 'raid'];

function parse(field: Field, value: string): Choices[Field] {
  if (value === 'random') return 'random';
  if (field === 'nightlord' || field === 'map') return Number(value);
  return value as Choices[Field];
}

function nightlordName(id: number): string {
  const n = NIGHTLORDS[id];
  return n ? `${n.name} (${n.title})` : '?';
}

export function App() {
  const [choices, setChoices] = useState<Choices>(DEFAULT_CHOICES);
  const [result, setResult] = useState<Roll | undefined>(() =>
    roll(SEEDS, DEFAULT_CHOICES, cryptoRng),
  );
  const [status, setStatus] = useState('');
  const [copied, setCopied] = useState(false);

  const applied = effective(choices);
  const matching = useMemo(() => candidates(SEEDS, choices).length, [choices]);

  const reroll = useCallback((c: Choices) => {
    setResult(roll(SEEDS, c, cryptoRng));
    setStatus('');
    setCopied(false);
  }, []);

  const change = (field: Field, value: string) => {
    const next = { ...choices, [field]: parse(field, value) } as Choices;
    setChoices(next);
    reroll(next);
  };

  /** Seeds left if `field` were set to `value`, for the option labels. */
  const countWith = (field: Field, value: string) =>
    candidates(SEEDS, { ...choices, [field]: parse(field, value) } as Choices).length;

  const locked = (field: Field) =>
    (field === 'hiddenMap' && applied.hiddenMap !== choices.hiddenMap) ||
    (field === 'everdark' && applied.everdark !== choices.everdark);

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
        {FIELDS.map((field) => (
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
            {locked(field) && (
              <small>
                {field === 'hiddenMap'
                  ? 'Great Hollow cannot hide its map.'
                  : 'This Nightlord has no Everdark version.'}
              </small>
            )}
          </label>
        ))}
        <p className="count" data-testid="matching">
          {matching} matching seed{matching === 1 ? '' : 's'}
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
