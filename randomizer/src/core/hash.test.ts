import { describe, expect, it } from 'vitest';
import { decodeChoices, encodeChoices } from './hash.ts';
import { type Choices, DEFAULT_CHOICES } from './roll.ts';

describe('choices in the URL', () => {
  it('round-trips', () => {
    const c: Choices = {
      depth: 3,
      bosses: ['0', '3e', '8'],
      map: 4,
      hiddenMap: 'yes',
      event: 'meteorstrike',
    };
    const hash = encodeChoices(c);
    expect(hash).not.toMatch(/depth|bosses|meteor/);
    expect(hash).toMatch(/^#[A-Za-z0-9_-]+$/);
    expect(atob(hash.slice(1).replaceAll('-', '+').replaceAll('_', '/'))).toBe(
      'depth=3&bosses=0,3e,8&map=4&hidden=yes&event=meteorstrike',
    );
    expect(decodeChoices(hash)).toEqual(c);
  });

  it('writes every boss as "all" and no boss as empty', () => {
    expect(atob(encodeChoices(DEFAULT_CHOICES).slice(1))).toContain('bosses=all');
    expect(decodeChoices(encodeChoices(DEFAULT_CHOICES))).toEqual(DEFAULT_CHOICES);
    const none = { ...DEFAULT_CHOICES, bosses: [] };
    expect(decodeChoices(encodeChoices(none)).bosses).toEqual([]);
  });

  it('uses the defaults for an empty or broken fragment', () => {
    expect(decodeChoices('')).toEqual(DEFAULT_CHOICES);
    expect(decodeChoices('#not base64!')).toEqual(DEFAULT_CHOICES);
    const broken = btoa('depth=9&bosses=0,zz,7e&map=12&hidden=maybe&event=party');
    expect(decodeChoices(`#${broken}`)).toEqual({
      ...DEFAULT_CHOICES,
      bosses: ['0'],
    });
  });
});
