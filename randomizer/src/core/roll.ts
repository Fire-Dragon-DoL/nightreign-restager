/**
 * Picking a seed and its Deep of Night options from the player's choices.
 *
 * The boss (a Nightlord in its normal or Everdark version) is picked with
 * equal chance among the ticked bosses, and a random map among the maps, each
 * counting only values that still have at least one matching seed. The seed is
 * then picked uniformly among the seeds that match everything, so a random
 * special event comes up as often as it does among those seeds. A random
 * hidden map is hidden once in HIDDEN_MAP_ODDS rolls.
 */
import { BOSSES, type Boss, MAPS, type Seed } from './seeds.ts';

export type Random = 'random';
export type YesNoRandom = 'yes' | 'no' | Random;

export interface Choices {
  /** Keys of the bosses the roll picks from (see BOSSES). */
  bosses: readonly string[];
  map: number | Random;
  hiddenMap: YesNoRandom;
  /** Special event kind (see EVENTS), 'none' for no event. */
  event: string | Random;
}

export const DEFAULT_CHOICES: Choices = {
  bosses: BOSSES.map((b) => b.key),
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

function canHide(map: number): boolean {
  return MAPS[map]?.canHide ?? false;
}

/** The ticked bosses, in list order. */
export function selectedBosses(c: Choices): Boss[] {
  return BOSSES.filter((b) => c.bosses.includes(b.key));
}

/** The choices the page actually applies (Great Hollow cannot hide its map). */
export function effective(c: Choices): Choices {
  const out = { ...c };
  if (typeof out.map === 'number' && !canHide(out.map)) out.hiddenMap = 'no';
  return out;
}

/** Seeds compatible with the fixed (non-random) choices. */
export function candidates(seeds: readonly Seed[], choices: Choices): Seed[] {
  const c = effective(choices);
  const lords = new Set(selectedBosses(c).map((b) => b.nightlord));
  return seeds.filter(
    (s) =>
      lords.has(s.nightlord) &&
      (c.map === 'random' || s.map === c.map) &&
      (c.event === 'random' || s.kind === (c.event === 'none' ? '' : c.event)) &&
      // Asking for a hidden map rules out the maps that cannot hide.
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
  const lords = new Set(pool.map((s) => s.nightlord));
  const boss = pick(
    selectedBosses(c).filter((b) => lords.has(b.nightlord)),
    rng,
  );
  if (!boss) return undefined;
  pool = pool.filter((s) => s.nightlord === boss.nightlord);
  if (c.map === 'random') pool = narrow(pool, (s) => s.map, rng);
  const seed = pick(pool, rng);
  if (!seed) return undefined;
  const hiddenMap =
    canHide(seed.map) &&
    (c.hiddenMap === 'yes' || (c.hiddenMap === 'random' && rng() < 1 / HIDDEN_MAP_ODDS));
  return { seed, everdark: boss.everdark, hiddenMap };
}

/** Cryptographically random numbers in [0, 1). */
export const cryptoRng: Rng = () => {
  const buf = new Uint32Array(1);
  crypto.getRandomValues(buf);
  return (buf[0] ?? 0) / 2 ** 32;
};
