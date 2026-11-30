/** Restager's next_seed.json for a roll (see the mod's README for the format). */
import type { Roll } from './roll.ts';

export const NEXT_SEED_FILE = 'next_seed.json';

export interface NextSeed {
  seedFinderID: string;
  everdark: boolean;
  hidden: 'map' | 'none';
}

export function nextSeed(r: Roll): NextSeed {
  return {
    seedFinderID: r.seed.id,
    everdark: r.everdark,
    hidden: r.hiddenMap ? 'map' : 'none',
  };
}

export function nextSeedJson(r: Roll): string {
  return `${JSON.stringify(nextSeed(r), null, 2)}\n`;
}
