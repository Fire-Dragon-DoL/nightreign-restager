import { describe, expect, it } from 'vitest';
import { bossChances, DEFAULT_CHOICES, type Rng, roll } from './roll.ts';
import { BOSSES, bossWeight, DEPTHS, SEEDS } from './seeds.ts';

/** The community sheet (Nightreign + The Forsaken Hollows 1.03.2), in %, Depth 1..5. */
const SHEET: Record<string, number[]> = {
  '0': [10.08, 8.06, 6.55, 5.04, 5.04],
  '0e': [0, 2.02, 3.53, 5.04, 5.04],
  '1': [10.08, 8.06, 6.55, 5.04, 5.04],
  '1e': [0, 2.02, 3.53, 5.04, 5.04],
  '2': [10.08, 8.06, 6.55, 5.04, 5.04],
  '2e': [0, 2.02, 3.53, 5.04, 5.04],
  '3': [5.04, 4.03, 3.28, 2.52, 2.52],
  '3e': [0, 1.01, 1.76, 2.52, 2.52],
  '4': [10.08, 8.06, 6.55, 5.04, 5.04],
  '4e': [0, 2.02, 3.53, 5.04, 5.04],
  '5': [10.08, 8.06, 6.55, 5.04, 5.04],
  '5e': [0, 2.02, 3.53, 5.04, 5.04],
  '6': [10.08, 8.06, 6.55, 5.04, 5.04],
  '6e': [0, 2.02, 3.53, 5.04, 5.04],
  '7': [7.06, 7.06, 7.06, 7.06, 7.06],
  '8': [16.13, 12.9, 10.48, 8.06, 8.06],
  '8e': [0, 3.23, 5.65, 8.06, 8.06],
  '9': [11.29, 11.29, 11.29, 11.29, 11.29],
};

function seeded(n: number): Rng {
  let a = n >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
  };
}

describe('depth odds', () => {
  it('reproduces every cell of the sheet', () => {
    expect(Object.keys(SHEET).sort()).toEqual(BOSSES.map((b) => b.key).sort());
    for (const depth of DEPTHS) {
      const total = BOSSES.reduce((sum, b) => sum + bossWeight(b, depth), 0);
      for (const b of BOSSES) {
        const pct = (100 * bossWeight(b, depth)) / total;
        expect(pct, `${b.key} at Depth ${depth}`).toBeCloseTo(SHEET[b.key]?.[depth - 1] ?? -1, 1);
      }
    }
  });

  it('reports the same chances for the whole list', () => {
    const chances = bossChances(SEEDS, { ...DEFAULT_CHOICES, depth: 3 });
    expect((chances.get('8') ?? 0) * 100).toBeCloseTo(10.48, 1);
    expect(chances.has('0e')).toBe(true);
    expect(bossChances(SEEDS, { ...DEFAULT_CHOICES, depth: 1 }).has('0e')).toBe(false);
  });

  it('rescales the odds to the ticked bosses', () => {
    // Harmonia 40 vs Night Aspect 17.5 at any Depth.
    const chances = bossChances(SEEDS, { ...DEFAULT_CHOICES, depth: 4, bosses: ['8', '7'] });
    expect(chances.get('8')).toBeCloseTo(20 / 37.5, 5);
    expect(chances.get('7')).toBeCloseTo(17.5 / 37.5, 5);
  });

  it('rolls bosses with those odds', () => {
    const rng = seeded(21);
    const n = 20_000;
    const got = new Map<string, number>();
    for (let i = 0; i < n; i++) {
      const r = roll(SEEDS, { ...DEFAULT_CHOICES, depth: 2 }, rng);
      if (!r) throw new Error('no roll');
      const key = `${r.seed.nightlord}${r.everdark ? 'e' : ''}`;
      got.set(key, (got.get(key) ?? 0) + 1);
    }
    for (const [key, row] of Object.entries(SHEET)) {
      expect(((got.get(key) ?? 0) / n) * 100, key).toBeCloseTo(row[1] ?? -1, -0.3);
    }
  });

  it('never rolls an Everdark boss at Depth 1', () => {
    const rng = seeded(22);
    for (let i = 0; i < 300; i++) {
      expect(roll(SEEDS, { ...DEFAULT_CHOICES, depth: 1 }, rng)?.everdark).toBe(false);
    }
    expect(roll(SEEDS, { ...DEFAULT_CHOICES, depth: 1, bosses: ['0e'] }, rng)).toBeUndefined();
  });
});
