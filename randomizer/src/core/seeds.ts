/**
 * The seed catalogue shared with the mod (../data/catalogue.json): every
 * nightreign-seed-finder.com seed with its Nightlord, map and special event.
 */
import catalogue from '../../../data/catalogue.json' with { type: 'json' };

export interface Nightlord {
  /** Index used by the catalogue and the game (0..9). */
  id: number;
  name: string;
  title: string;
  /** Whether an Everdark version exists. */
  everdark: boolean;
}

export const NIGHTLORDS: readonly Nightlord[] = [
  { id: 0, name: 'Gladius', title: 'Tricephalos', everdark: true },
  { id: 1, name: 'Adel', title: 'Gaping Jaw', everdark: true },
  { id: 2, name: 'Gnoster', title: 'Sentient Pest', everdark: true },
  { id: 3, name: 'Maris', title: 'Augur', everdark: true },
  { id: 4, name: 'Libra', title: 'Equilibrious Beast', everdark: true },
  { id: 5, name: 'Fulghor', title: 'Darkdrift Knight', everdark: true },
  { id: 6, name: 'Caligo', title: 'Fissure in the Fog', everdark: true },
  { id: 7, name: 'Heolstor', title: 'Night Aspect', everdark: false },
  { id: 8, name: 'Harmonia', title: 'Balancers', everdark: true },
  { id: 9, name: 'Straghess', title: 'Dreglord', everdark: false },
];

/** A Nightlord in one version: what the player ticks in the boss list. */
/**
 * Deep of Night boss weights (Nightreign + The Forsaken Hollows 1.03.2, from
 * the community "Deep of Night Nightlord Chances w/ DLC Nightlords" sheet).
 * Each Nightlord has a base weight; at Depth 2+ a share of it goes to the
 * Everdark version. Night Aspect and Dreglord keep their whole weight.
 */
export const DEPTH_WEIGHT: Readonly<Record<number, number>> = {
  0: 25, // Gladius
  1: 25, // Adel
  2: 25, // Gnoster
  3: 12.5, // Maris
  4: 25, // Libra
  5: 25, // Fulghor
  6: 25, // Caligo
  7: 17.5, // Heolstor
  8: 40, // Harmonia
  9: 28, // Straghess
};

/** Share of a Nightlord's weight that goes to its Everdark version, by Depth. */
export const EVERDARK_SHARE: Readonly<Record<number, number>> = {
  1: 0,
  2: 0.2,
  3: 0.35,
  4: 0.5,
  5: 0.5,
};

export const DEPTHS = [1, 2, 3, 4, 5] as const;
export type Depth = (typeof DEPTHS)[number];

export interface Boss {
  /** "0" for normal Gladius, "0e" for Everdark Gladius. */
  key: string;
  nightlord: number;
  everdark: boolean;
}

export const BOSSES: readonly Boss[] = NIGHTLORDS.flatMap((n) => [
  { key: String(n.id), nightlord: n.id, everdark: false },
  ...(n.everdark ? [{ key: `${n.id}e`, nightlord: n.id, everdark: true }] : []),
]);

export function bossName(b: Pick<Boss, 'nightlord' | 'everdark'>): string {
  const n = NIGHTLORDS[b.nightlord];
  if (!n) return '?';
  return `${b.everdark ? 'Everdark ' : ''}${n.name} (${n.title})`;
}

export interface MapType {
  /** Terrain index used by the catalogue (0..5). */
  id: number;
  name: string;
  /** Whether Deep of Night can hide this map's points of interest. */
  canHide: boolean;
}

export const MAPS: readonly MapType[] = [
  { id: 0, name: 'Normal', canHide: true },
  { id: 1, name: 'Mountaintop', canHide: true },
  { id: 2, name: 'Crater', canHide: true },
  { id: 3, name: 'Rotted Woods', canHide: true },
  { id: 4, name: 'Great Hollow', canHide: false },
  { id: 5, name: 'Noklateo', canHide: true },
];

/** Website event key ("gladiusRaidDay2") to a readable label ("Gladius Raid, day 2"). */
const EVENT_NAMES: Record<string, string> = {
  augurraid: 'Augur Raid',
  balancersraid: 'Balancers Raid',
  caligoraid: 'Caligo Raid',
  extraboss: 'Extra Night Boss',
  fellomen: 'Fellomen Raid',
  frenzytower: 'Frenzy Tower',
  gladiusraid: 'Gladius Raid',
  gnosterplague: 'Gnoster Plague',
  libracurse: 'Libra Curse',
  mausoleum: 'Walking Mausoleum',
  meteorstrike: 'Meteor Strike',
  nighthorde: 'Night Horde',
  sorcerersrise: 'Difficult Sorcerers Rise',
};

export interface Seed {
  /** seedFinderID, as on the website ("042", "1112"). */
  id: string;
  nightlord: number;
  map: number;
  /** Website special-event key, '' for none. */
  event: string;
  /** The event without its day ("gladiusraid"), '' for none. */
  kind: string;
}

interface CatalogueEntry {
  id: string;
  nightlord: number;
  terrain: number;
  event?: string;
}

export function eventKind(event: string): string {
  return event.toLowerCase().replace(/day\d$/, '');
}

/** Every special event, by name, for the event choice. */
export const EVENTS: readonly { kind: string; name: string }[] = Object.entries(EVENT_NAMES)
  .map(([kind, name]) => ({ kind, name }))
  .sort((a, b) => a.name.localeCompare(b.name));

export function eventLabel(event: string): string {
  if (!event) return 'None';
  const name = EVENT_NAMES[eventKind(event)] ?? event;
  const day = /day(\d)$/i.exec(event)?.[1];
  return day ? `${name}, day ${day}` : name;
}

export function toSeeds(entries: readonly CatalogueEntry[]): Seed[] {
  return entries.map((e) => ({
    id: e.id,
    nightlord: e.nightlord,
    map: e.terrain,
    event: e.event ?? '',
    kind: eventKind(e.event ?? ''),
  }));
}

export const SEEDS: readonly Seed[] = toSeeds(catalogue.patterns);

/** How often the game rolls this boss at a Depth, relative to the others. */
export function bossWeight(b: Pick<Boss, 'nightlord' | 'everdark'>, depth: Depth): number {
  const w = DEPTH_WEIGHT[b.nightlord] ?? 0;
  if (!NIGHTLORDS[b.nightlord]?.everdark) return b.everdark ? 0 : w;
  const share = EVERDARK_SHARE[depth] ?? 0;
  return w * (b.everdark ? share : 1 - share);
}
