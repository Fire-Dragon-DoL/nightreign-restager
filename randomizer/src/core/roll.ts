/**
 * Picking a seed and its Deep of Night options from the player's choices.
 *
 * The Nightlord is picked with equal chance among the selected Nightlords, and
 * every other "random" choice among its possible values, counting only values
 * that still have at least one matching seed (Nightlord first, then map). The
 * seed is then picked uniformly among the seeds that match everything, so a
 * random special event comes up as often as it does among those seeds. A random hidden map is hidden once in HIDDEN_MAP_ODDS rolls.
 */
import { MAPS, NIGHTLORDS, type Seed } from './seeds.ts';

export type Random = 'random';
export type YesNoRandom = 'yes' | 'no' | Random;

export interface Choices {
  /** Nightlords the roll picks from; one entry fixes the Nightlord. */
  nightlords: readonly number[];
  everdark: 'normal' | 'everdark' | Random;
  map: number | Random;
  hiddenMap: YesNoRandom;
  /** Special event kind (see EVENTS), 'none' for no event. */
  event: string | Random;
}

export const DEFAULT_CHOICES: Choices = {
  nightlords: NIGHTLORDS.map((n) => n.id),
  everdark: 'random',
  map: 'random',
  hiddenMap: 'random',
  event: 'random',
};

export interface Roll {
  seed: Seed;
  everdark: boolean;
  hiddenMap: boolean;
}

/** A random hidden map is hidden in 1 roll out of this many. */
export const HIDDEN_MAP_ODDS = 7;

/** Returns a number in [0, 1). */
export type Rng = () => number;

export function pick<T>(items: readonly T[], rng: Rng): T | undefined {
  if (items.length === 0) return undefined;
  return items[Math.min(items.length - 1, Math.floor(rng() * items.length))];
}

function hasEverdark(nightlord: number): boolean {
  return NIGHTLORDS[nightlord]?.everdark ?? false;
}

function canHide(map: number): boolean {
  return MAPS[map]?.canHide ?? false;
}

/** The choices the page actually applies (Great Hollow cannot hide its map, etc.). */
export function effective(c: Choices): Choices {
  const out = { ...c };
  if (typeof out.map === 'number' && !canHide(out.map)) out.hiddenMap = 'no';
  if (!out.nightlords.some(hasEverdark)) out.everdark = 'normal';
  return out;
}

/** Seeds compatible with the fixed (non-random) choices. */
export function candidates(seeds: readonly Seed[], choices: Choices): Seed[] {
  const c = effective(choices);
  return seeds.filter(
    (s) =>
      c.nightlords.includes(s.nightlord) &&
      (c.map === 'random' || s.map === c.map) &&
      (c.event === 'random' || s.kind === (c.event === 'none' ? '' : c.event)) &&
      // Asking for Everdark or a hidden map rules out what cannot have them.
      (c.everdark !== 'everdark' || hasEverdark(s.nightlord)) &&
      (c.hiddenMap !== 'yes' || canHide(s.map)),
  );
}

function narrow<K>(pool: Seed[], key: (s: Seed) => K, rng: Rng): Seed[] {
  const values = [...new Set(pool.map(key))];
  const chosen = pick(values, rng);
  return pool.filter((s) => key(s) === chosen);
}

/** Roll a seed and its options, or undefined when no seed matches the choices. */
export function roll(seeds: readonly Seed[], choices: Choices, rng: Rng): Roll | undefined {
  const c = effective(choices);
  let pool = candidates(seeds, c);
  pool = narrow(pool, (s) => s.nightlord, rng);
  if (c.map === 'random') pool = narrow(pool, (s) => s.map, rng);
  const seed = pick(pool, rng);
  if (!seed) return undefined;
  const everdark =
    hasEverdark(seed.nightlord) &&
    (c.everdark === 'everdark' || (c.everdark === 'random' && rng() < 0.5));
  const hiddenMap =
    canHide(seed.map) &&
    (c.hiddenMap === 'yes' || (c.hiddenMap === 'random' && rng() < 1 / HIDDEN_MAP_ODDS));
  return { seed, everdark, hiddenMap };
}

/** Cryptographically random numbers in [0, 1). */
export const cryptoRng: Rng = () => {
  const buf = new Uint32Array(1);
  crypto.getRandomValues(buf);
  return (buf[0] ?? 0) / 2 ** 32;
};
