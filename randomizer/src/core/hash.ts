/**
 * The choices as a URL fragment, so reloading or bookmarking the page keeps
 * them (works on file:// too). The fragment is base64url of
 * "depth=3&bosses=0,0e,8&map=random&hidden=random&event=random", so it does
 * not spoil the choices at a glance. Unknown or invalid values fall back to
 * the default for that choice.
 */
import { type Choices, DEFAULT_CHOICES } from './roll.ts';
import { BOSSES, DEPTHS, type Depth, EVENTS, MAPS } from './seeds.ts';

const ALL = 'all';

export function encodeChoices(c: Choices): string {
  const bosses =
    c.bosses.length === BOSSES.length
      ? ALL
      : BOSSES.filter((b) => c.bosses.includes(b.key))
          .map((b) => b.key)
          .join(',');
  const params = new URLSearchParams({
    depth: String(c.depth),
    bosses,
    map: String(c.map),
    hidden: c.hiddenMap,
    event: c.event,
  });
  return `#${toBase64Url(params.toString().replaceAll('%2C', ','))}`;
}

function toBase64Url(text: string): string {
  return btoa(text).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
}

function fromBase64Url(text: string): string {
  try {
    return atob(text.replaceAll('-', '+').replaceAll('_', '/'));
  } catch {
    return '';
  }
}

export function decodeChoices(hash: string): Choices {
  const p = new URLSearchParams(fromBase64Url(hash.replace(/^#/, '')));
  const c: Choices = { ...DEFAULT_CHOICES };

  const depth = p.get('depth');
  if (depth === 'normal') c.depth = 'normal';
  else if (DEPTHS.includes(Number(depth) as Depth)) c.depth = Number(depth) as Depth;

  const bosses = p.get('bosses');
  if (bosses === ALL) c.bosses = DEFAULT_CHOICES.bosses;
  else if (bosses !== null) {
    const keys = bosses.split(',');
    c.bosses = BOSSES.filter((b) => keys.includes(b.key)).map((b) => b.key);
  }

  const map = p.get('map');
  if (map === 'random') c.map = 'random';
  else if (MAPS.some((m) => String(m.id) === map)) c.map = Number(map);

  const hidden = p.get('hidden');
  if (hidden === 'yes' || hidden === 'no' || hidden === 'random') c.hiddenMap = hidden;

  const event = p.get('event');
  if (event === 'random' || event === 'none' || EVENTS.some((e) => e.kind === event)) {
    c.event = event ?? 'random';
  }
  return c;
}
