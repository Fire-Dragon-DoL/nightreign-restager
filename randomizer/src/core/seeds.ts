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

/** Events the seed finder counts as raids. */
const RAID_EVENTS = ['augurraid', 'balancersraid', 'caligoraid', 'fellomen', 'gladiusraid'];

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
  raid: boolean;
}

interface CatalogueEntry {
  id: string;
  nightlord: number;
  terrain: number;
  event?: string;
}

function eventBase(event: string): string {
  return event.toLowerCase().replace(/day\d$/, '');
}

export function isRaid(event: string): boolean {
  return RAID_EVENTS.includes(eventBase(event));
}

export function eventLabel(event: string): string {
  if (!event) return 'None';
  const name = EVENT_NAMES[eventBase(event)] ?? event;
  const day = /day(\d)$/i.exec(event)?.[1];
  return day ? `${name}, day ${day}` : name;
}

export function toSeeds(entries: readonly CatalogueEntry[]): Seed[] {
  return entries.map((e) => ({
    id: e.id,
    nightlord: e.nightlord,
    map: e.terrain,
    event: e.event ?? '',
    raid: isRaid(e.event ?? ''),
  }));
}

export const SEEDS: readonly Seed[] = toSeeds(catalogue.patterns);
