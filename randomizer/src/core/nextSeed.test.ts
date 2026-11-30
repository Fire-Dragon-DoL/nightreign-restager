import { describe, expect, it } from 'vitest';
import { nextSeedJson } from './nextSeed.ts';

describe('next_seed.json', () => {
  it('matches the format Restager reads', () => {
    const seed = { id: '1112', nightlord: 8, map: 3, event: '', raid: false };
    expect(nextSeedJson({ seed, everdark: true, hiddenMap: false })).toBe(
      '{\n  "seedFinderID": "1112",\n  "everdark": true,\n  "hidden": "none"\n}\n',
    );
    expect(JSON.parse(nextSeedJson({ seed, everdark: false, hiddenMap: true }))).toEqual({
      seedFinderID: '1112',
      everdark: false,
      hidden: 'map',
    });
  });
});
