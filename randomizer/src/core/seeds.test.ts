import { describe, expect, it } from 'vitest';
import { eventLabel, isRaid, MAPS, NIGHTLORDS, SEEDS } from './seeds.ts';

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

  it('has raids for some combinations and not others', () => {
    expect(SEEDS.some((s) => s.raid)).toBe(true);
    expect(SEEDS.some((s) => !s.raid)).toBe(true);
  });
});

describe('events', () => {
  it('recognises the five raids', () => {
    for (const e of [
      'augurraidDay1',
      'balancersRaidDay1',
      'caligoRaidDay2',
      'fellomenDay2',
      'gladiusRaidDay1',
    ]) {
      expect(isRaid(e)).toBe(true);
    }
    for (const e of ['', 'nighthordeDay2', 'libracurseDay1', 'frenzytower', 'mausoleum']) {
      expect(isRaid(e)).toBe(false);
    }
  });

  it('labels events', () => {
    expect(eventLabel('gladiusRaidDay2')).toBe('Gladius Raid, day 2');
    expect(eventLabel('frenzytower')).toBe('Frenzy Tower');
    expect(eventLabel('')).toBe('None');
  });
});
