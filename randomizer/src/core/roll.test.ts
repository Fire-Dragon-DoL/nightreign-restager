import { describe, expect, it } from 'vitest';
import { type Choices, candidates, DEFAULT_CHOICES, effective, type Rng, roll } from './roll.ts';
import type { Seed } from './seeds.ts';
import { SEEDS } from './seeds.ts';

/** Deterministic generator for tests (mulberry32). */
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

const choices = (c: Partial<Choices>): Choices => ({ ...DEFAULT_CHOICES, ...c });

describe('roll', () => {
  it('respects fixed choices', () => {
    const rng = seeded(1);
    for (let i = 0; i < 200; i++) {
      const r = roll(SEEDS, choices({ nightlord: 8, map: 3, raid: 'no' }), rng);
      expect(r).toBeDefined();
      expect(r?.seed).toMatchObject({ nightlord: 8, map: 3, raid: false });
    }
  });

  it('returns undefined when nothing matches', () => {
    const none: Seed[] = [{ id: '000', nightlord: 0, map: 0, event: '', raid: false }];
    expect(roll(none, choices({ raid: 'yes' }), seeded(2))).toBeUndefined();
    expect(roll(none, choices({ nightlord: 1 }), seeded(2))).toBeUndefined();
  });

  it('never hides the Great Hollow map', () => {
    const rng = seeded(3);
    for (let i = 0; i < 200; i++) {
      const r = roll(SEEDS, choices({ map: 4, hiddenMap: 'yes' }), rng);
      expect(r?.seed.map).toBe(4);
      expect(r?.hiddenMap).toBe(false);
    }
    expect(effective(choices({ map: 4, hiddenMap: 'yes' })).hiddenMap).toBe('no');
  });

  it('leaves Great Hollow out of a random map when the map must be hidden', () => {
    const pool = candidates(SEEDS, choices({ hiddenMap: 'yes' }));
    expect(pool.some((s) => s.map === 4)).toBe(false);
    const rng = seeded(4);
    for (let i = 0; i < 200; i++) {
      const r = roll(SEEDS, choices({ hiddenMap: 'yes' }), rng);
      expect(r?.hiddenMap).toBe(true);
      expect(r?.seed.map).not.toBe(4);
    }
  });

  it('never makes Night Aspect or Dreglord Everdark', () => {
    const rng = seeded(5);
    for (const nightlord of [7, 9]) {
      for (let i = 0; i < 100; i++) {
        expect(roll(SEEDS, choices({ nightlord, everdark: 'everdark' }), rng)?.everdark).toBe(
          false,
        );
      }
    }
    // A random Nightlord with Everdark requested skips them.
    for (let i = 0; i < 200; i++) {
      const r = roll(SEEDS, choices({ everdark: 'everdark' }), rng);
      expect(r?.everdark).toBe(true);
      expect([7, 9]).not.toContain(r?.seed.nightlord);
    }
  });

  it('applies fixed everdark and hidden choices', () => {
    const rng = seeded(6);
    const r = roll(SEEDS, choices({ nightlord: 0, everdark: 'normal', hiddenMap: 'no' }), rng);
    expect(r).toMatchObject({ everdark: false, hiddenMap: false });
    const s = roll(
      SEEDS,
      choices({ nightlord: 0, everdark: 'everdark', map: 0, hiddenMap: 'yes' }),
      rng,
    );
    expect(s).toMatchObject({ everdark: true, hiddenMap: true });
  });

  it('gives every Nightlord and every map an equal chance when random', () => {
    const rng = seeded(7);
    const lords = new Map<number, number>();
    const maps = new Map<number, number>();
    const n = 12_000;
    for (let i = 0; i < n; i++) {
      const r = roll(SEEDS, DEFAULT_CHOICES, rng);
      if (!r) throw new Error('no roll');
      lords.set(r.seed.nightlord, (lords.get(r.seed.nightlord) ?? 0) + 1);
      maps.set(r.seed.map, (maps.get(r.seed.map) ?? 0) + 1);
    }
    expect(lords.size).toBe(10);
    expect(maps.size).toBe(6);
    for (const count of lords.values()) expect(Math.abs(count - n / 10)).toBeLessThan(n * 0.02);
    for (const count of maps.values()) expect(Math.abs(count - n / 6)).toBeLessThan(n * 0.02);
  });

  it('randomises everdark and the hidden map about half the time', () => {
    const rng = seeded(8);
    let dark = 0;
    let hidden = 0;
    const n = 4000;
    for (let i = 0; i < n; i++) {
      const r = roll(SEEDS, choices({ nightlord: 0, map: 0 }), rng);
      if (r?.everdark) dark++;
      if (r?.hiddenMap) hidden++;
    }
    expect(Math.abs(dark - n / 2)).toBeLessThan(n * 0.05);
    expect(Math.abs(hidden - n / 2)).toBeLessThan(n * 0.05);
  });
});
