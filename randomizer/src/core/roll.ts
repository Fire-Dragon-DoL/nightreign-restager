/**
 * Picking a seed and its Deep of Night options from the player's choices.
 *
 * Every "random" choice picks one of its possible values with equal chance,
 * among the values that still have at least one matching seed (Nightlord
 * first, then map, then raid). The seed is then picked uniformly among the
 * seeds that match everything.
 */
import { MAPS, NIGHTLORDS, type Seed } from './seeds.ts';

export type Random = 'random';
export type YesNoRandom = 'yes' | 'no' | Random;

export interface Choices {
  nightlord: number | Random;
  everdark: 'normal' | 'everdark' | Random;
  map: number | Random;
  hiddenMap: YesNoRandom;
  raid: YesNoRandom;
}

export const DEFAULT_CHOICES: Choices = {
  nightlord: 'random',
  everdark: 'random',
  map: 'random',
  hiddenMap: 'random',
  raid: 'random',
};

export interface Roll {
  seed: Seed;
  everdark: boolean;
  hiddenMap: boolean;
}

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
  if (typeof out.nightlord === 'number' && !hasEverdark(out.nightlord)) out.everdark = 'normal';
  return out;
}

/** Seeds compatible with the fixed (non-random) choices. */
export function candidates(seeds: readonly Seed[], choices: Choices): Seed[] {
  const c = effective(choices);
  return seeds.filter(
    (s) =>
      (c.nightlord === 'random' || s.nightlord === c.nightlord) &&
      (c.map === 'random' || s.map === c.map) &&
      (c.raid === 'random' || s.raid === (c.raid === 'yes')) &&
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
  if (c.nightlord === 'random') pool = narrow(pool, (s) => s.nightlord, rng);
  if (c.map === 'random') pool = narrow(pool, (s) => s.map, rng);
  if (c.raid === 'random') pool = narrow(pool, (s) => s.raid, rng);
  const seed = pick(pool, rng);
  if (!seed) return undefined;
  const everdark =
    hasEverdark(seed.nightlord) &&
    (c.everdark === 'everdark' || (c.everdark === 'random' && rng() < 0.5));
  const hiddenMap =
    canHide(seed.map) && (c.hiddenMap === 'yes' || (c.hiddenMap === 'random' && rng() < 0.5));
  return { seed, everdark, hiddenMap };
}

/** Cryptographically random numbers in [0, 1). */
export const cryptoRng: Rng = () => {
  const buf = new Uint32Array(1);
  crypto.getRandomValues(buf);
  return (buf[0] ?? 0) / 2 ** 32;
};
