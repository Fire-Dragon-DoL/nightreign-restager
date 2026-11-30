import { describe, expect, it } from 'vitest';
import { EVENTS, eventKind, eventLabel, MAPS, NIGHTLORDS, SEEDS } from './seeds.ts';

describe('seed catalogue', () => {
  it('holds every seed finder record', () => {
    expect(SEEDS).toHaveLength(520);
    expect(new Set(SEEDS.map((s) => s.id)).size).toBe(520);
    for (const s of SEEDS) {
      expect(NIGHTLORDS[s.nightlord]).toBeDefined();
      expect(MAPS[s.map]).toBeDefined();
    }
  });

  it('knows seed 1112', () => {
    expect(SEEDS.find((s) => s.id === '1112')).toMatchObject({ nightlord: 8, map: 3 });
  });

  it('names every special event in the catalogue', () => {
    const names = new Set(EVENTS.map((e) => e.kind));
    for (const s of SEEDS) if (s.kind) expect(names).toContain(s.kind);
    for (const e of EVENTS) expect(SEEDS.some((s) => s.kind === e.kind)).toBe(true);
    expect(SEEDS.some((s) => s.kind === '')).toBe(true);
  });
});

describe('events', () => {
  it('groups an event across its days', () => {
    expect(eventKind('gladiusRaidDay1')).toBe('gladiusraid');
    expect(eventKind('gladiusRaidDay2')).toBe('gladiusraid');
    expect(eventKind('frenzytower')).toBe('frenzytower');
    expect(eventKind('')).toBe('');
  });

  it('labels events', () => {
    expect(eventLabel('gladiusRaidDay2')).toBe('Gladius Raid, day 2');
    expect(eventLabel('frenzytower')).toBe('Frenzy Tower');
    expect(eventLabel('')).toBe('None');
  });
});
