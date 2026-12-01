import { describe, expect, it } from 'vitest';
import {
  type Choices,
  candidates,
  DEFAULT_CHOICES,
  effective,
  HIDDEN_MAP_ODDS,
  type Rng,
  roll,
} from './roll.ts';
import type { Seed } from './seeds.ts';
import { BOSSES, SEEDS } from './seeds.ts';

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
      const r = roll(SEEDS, choices({ bosses: ['8'], map: 3, event: 'none' }), rng);
      expect(r).toBeDefined();
      expect(r?.seed).toMatchObject({ nightlord: 8, map: 3, kind: '' });
    }
  });

  it('returns undefined when nothing matches', () => {
    const none: Seed[] = [{ id: '000', nightlord: 0, map: 0, event: '', kind: '' }];
    expect(roll(none, choices({ event: 'frenzytower' }), seeded(2))).toBeUndefined();
    expect(roll(none, choices({ bosses: ['1', '1e'] }), seeded(2))).toBeUndefined();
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
    expect(BOSSES.filter((b) => b.everdark).map((b) => b.nightlord)).not.toContain(7);
    expect(BOSSES.filter((b) => b.everdark).map((b) => b.nightlord)).not.toContain(9);
    expect(BOSSES).toHaveLength(18);
  });

  it('applies the version of the picked boss', () => {
    const rng = seeded(6);
    for (let i = 0; i < 100; i++) {
      expect(roll(SEEDS, choices({ bosses: ['0'] }), rng)).toMatchObject({ everdark: false });
      expect(roll(SEEDS, choices({ bosses: ['0e'] }), rng)).toMatchObject({ everdark: true });
    }
    const s = roll(SEEDS, choices({ bosses: ['0e'], map: 0, hiddenMap: 'yes' }), rng);
    expect(s).toMatchObject({ everdark: true, hiddenMap: true });
    const r = roll(SEEDS, choices({ bosses: ['0'], hiddenMap: 'no' }), rng);
    expect(r?.hiddenMap).toBe(false);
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
    // 18 bosses: Night Aspect and Dreglord have one version, the others two.
    expect(Math.abs((lords.get(7) ?? 0) - n / 18)).toBeLessThan(n * 0.02);
    expect(Math.abs((lords.get(0) ?? 0) - (2 * n) / 18)).toBeLessThan(n * 0.02);
    expect(maps.size).toBe(6);
    for (const count of maps.values()) expect(Math.abs(count - n / 6)).toBeLessThan(n * 0.02);
  });

  it('picks each version half the time when both are ticked, and hides the map once in seven', () => {
    const rng = seeded(8);
    let dark = 0;
    let hidden = 0;
    const n = 4000;
    for (let i = 0; i < n; i++) {
      const r = roll(SEEDS, choices({ bosses: ['0', '0e'], map: 0 }), rng);
      if (r?.everdark) dark++;
      if (r?.hiddenMap) hidden++;
    }
    expect(Math.abs(dark - n / 2)).toBeLessThan(n * 0.05);
    expect(Math.abs(hidden - n / HIDDEN_MAP_ODDS)).toBeLessThan(n * 0.03);
  });

  it('picks only among the ticked bosses, each equally', () => {
    const rng = seeded(9);
    const ticked = ['4', '3e', '0e', '7'];
    const got = new Map<string, number>();
    const n = 8000;
    for (let i = 0; i < n; i++) {
      const r = roll(SEEDS, choices({ bosses: ticked }), rng);
      if (!r) throw new Error('no roll');
      const key = `${r.seed.nightlord}${r.everdark ? 'e' : ''}`;
      got.set(key, (got.get(key) ?? 0) + 1);
    }
    expect([...got.keys()].sort()).toEqual([...ticked].sort());
    for (const count of got.values()) expect(Math.abs(count - n / 4)).toBeLessThan(n * 0.03);
  });

  it('skips ticked bosses with no matching seed', () => {
    const none: Seed[] = [{ id: '000', nightlord: 0, map: 0, event: '', kind: '' }];
    const rng = seeded(10);
    for (let i = 0; i < 50; i++) {
      expect(roll(none, choices({ bosses: ['1', '0e'] }), rng)).toMatchObject({ everdark: true });
    }
  });

  it('picks no event or the chosen one', () => {
    const rng = seeded(12);
    for (let i = 0; i < 200; i++) {
      expect(roll(SEEDS, choices({ event: 'none' }), rng)?.seed.event).toBe('');
      expect(roll(SEEDS, choices({ event: 'meteorstrike' }), rng)?.seed.kind).toBe('meteorstrike');
    }
  });

  it('matches nothing with no boss ticked', () => {
    expect(roll(SEEDS, choices({ bosses: [] }), seeded(11))).toBeUndefined();
  });
});
