/**
 * Picking a seed and its Deep of Night options from the player's choices.
 *
 * The boss (a Nightlord in its normal or Everdark version) is picked among the
 * ticked bosses: with equal chance at Normal depth, or with the game's Deep of
 * Night odds for the chosen Depth. A random map is picked among the maps with
 * equal chance. Both count only values that still have a matching seed. The seed is
 * then picked uniformly among the seeds that match everything, so a random
 * special event comes up as often as it does among those seeds. A random
 * hidden map is hidden once in HIDDEN_MAP_ODDS rolls.
 */
import { BOSSES, type Boss, bossWeight, type Depth, MAPS, type Seed } from './seeds.ts';

export type Random = 'random';
export type YesNoRandom = 'yes' | 'no' | Random;

export interface Choices {
  /** 'normal': ticked bosses have equal chances; 1..5: the game's odds at that Depth. */
  depth: 'normal' | Depth;
  /** Keys of the bosses the roll picks from (see BOSSES). */
  bosses: readonly string[];
  map: number | Random;
  hiddenMap: YesNoRandom;
  /** Special event kind (see EVENTS), 'none' for no event. */
  event: string | Random;
}

export const DEFAULT_CHOICES: Choices = {
  depth: 'normal',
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

/** Relative chance of a boss under the chosen depth (0: never rolled). */
export function weightOf(b: Boss, c: Pick<Choices, 'depth'>): number {
  return c.depth === 'normal' ? 1 : bossWeight(b, c.depth);
}

/** The ticked bosses that can be rolled at the chosen depth, in list order. */
export function selectedBosses(c: Choices): Boss[] {
  return BOSSES.filter((b) => c.bosses.includes(b.key) && weightOf(b, c) > 0);
}

export function pickWeighted<T>(
  items: readonly T[],
  weight: (t: T) => number,
  rng: Rng,
): T | undefined {
  const total = items.reduce((sum, t) => sum + weight(t), 0);
  if (total <= 0) return undefined;
  let x = rng() * total;
  for (const t of items) {
    x -= weight(t);
    if (x < 0) return t;
  }
  return items[items.length - 1];
}

/** Each rollable boss and its chance (0..1) with the current choices. */
export function bossChances(seeds: readonly Seed[], c: Choices): Map<string, number> {
  const lords = new Set(candidates(seeds, c).map((s) => s.nightlord));
  const live = selectedBosses(c).filter((b) => lords.has(b.nightlord));
  const total = live.reduce((sum, b) => sum + weightOf(b, c), 0);
  return new Map(live.map((b) => [b.key, weightOf(b, c) / total]));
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
  const boss = pickWeighted(
    selectedBosses(c).filter((b) => lords.has(b.nightlord)),
    (b) => weightOf(b, c),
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
