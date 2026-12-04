import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { expect, test } from '@playwright/test';

const page_url = pathToFileURL(resolve(import.meta.dirname, '../dist/index.html')).href;

test('rolls a matching seed and saves next_seed.json over file://', async ({ page }) => {
  // Capture what the page writes instead of opening a real save dialog.
  await page.addInitScript(() => {
    const w = window as unknown as { saved: string[]; showSaveFilePicker: unknown };
    w.saved = [];
    w.showSaveFilePicker = async () => ({
      createWritable: async () => ({
        write: async (data: string) => {
          w.saved.push(data);
        },
        close: async () => {},
      }),
    });
  });
  await page.goto(page_url);

  await page.getByRole('button', { name: 'None', exact: true }).click();
  await page.getByLabel('Everdark Harmonia (Balancers)').check();
  await page.selectOption('select[name=map]', '3');
  await page.selectOption('select[name=hiddenMap]', 'yes');
  await page.selectOption('select[name=event]', 'none');
  await expect(page.getByTestId('nightlord')).toHaveText('Harmonia (Balancers), Everdark');
  await expect(page.getByTestId('map')).toHaveText('Rotted Woods, points of interest hidden');

  const first = await page.getByTestId('seed').textContent();
  await page.getByRole('button', { name: 'Re-roll' }).click();
  await expect(page.getByTestId('map')).toContainText('Rotted Woods');

  await page.getByRole('button', { name: 'Save next_seed.json' }).click();
  await expect(page.getByRole('status')).toContainText('Saved');
  const saved = await page.evaluate(() => (window as unknown as { saved: string[] }).saved);
  expect(saved).toHaveLength(1);
  const json = JSON.parse(saved[0] ?? '');
  expect(json).toEqual({
    seedFinderID: await page.getByTestId('seed').textContent(),
    everdark: true,
    hidden: 'map',
  });
  expect(first).toMatch(/^\d{3,4}$/);
});

test('Great Hollow forces the map to stay visible', async ({ page }) => {
  await page.goto(page_url);
  await page.selectOption('select[name=hiddenMap]', 'yes');
  await page.selectOption('select[name=map]', '4');
  await expect(page.locator('select[name=hiddenMap]')).toBeDisabled();
  await expect(page.locator('select[name=hiddenMap]')).toHaveValue('no');
  await expect(page.getByTestId('json')).toContainText('"hidden": "none"');
});

test('shows when nothing matches', async ({ page }) => {
  await page.goto(page_url);
  await page.getByRole('button', { name: 'None', exact: true }).click();
  await page.getByLabel('Libra (Equilibrious Beast)', { exact: true }).check();
  await page.selectOption('select[name=map]', '2');
  // Libra on Crater has no Balancers Raid seeds: the option says so and cannot be picked.
  await expect(page.locator('select[name=event] option[value=balancersraid]')).toBeDisabled();
  await expect(page.locator('select[name=event] option[value=balancersraid]')).toContainText(
    '(no seeds)',
  );
});

test('copies the seed number and links to Seed Finder', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.goto(page_url);
  const seed = (await page.getByTestId('seed').textContent()) ?? '';
  await page.getByRole('button', { name: 'Copy seed number' }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(seed);
  await expect(page.getByRole('link', { name: /Seed Finder/ })).toHaveAttribute(
    'href',
    `https://nightreign-seed-finder.com/result/${seed}`,
  );
});

test('keeps the seed details behind a spoiler', async ({ page }) => {
  await page.goto(page_url);
  await expect(page.getByTestId('nightlord')).toBeHidden();
  await page.getByText('Spoiler', { exact: true }).click();
  await expect(page.getByTestId('nightlord')).toBeVisible();
});

test('picks among the checked bosses only', async ({ page }) => {
  await page.goto(page_url);
  await page.getByRole('button', { name: 'None', exact: true }).click();
  await expect(page.getByTestId('matching')).toHaveText('Select at least one boss.');
  await page.getByLabel('Libra (Equilibrious Beast)', { exact: true }).check();
  await page.getByLabel('Everdark Maris (Augur)').check();
  await page.getByLabel('Everdark Gladius (Tricephalos)').check();
  for (let i = 0; i < 15; i++) {
    await page.getByRole('button', { name: 'Re-roll' }).click();
    await expect(page.getByTestId('nightlord')).toHaveText(
      /^(Libra \(Equilibrious Beast\)|Maris \(Augur\), Everdark|Gladius \(Tricephalos\), Everdark)$/,
    );
  }
});

test('Normals and Everdarks tick one version of every boss', async ({ page }) => {
  await page.goto(page_url);
  await expect(page.locator('input[name=boss]')).toHaveCount(18);
  await page.getByRole('button', { name: 'Everdarks' }).click();
  await expect(page.locator('input[name=boss]:checked')).toHaveCount(8);
  await expect(page.getByLabel('Heolstor (Night Aspect)')).not.toBeChecked();
  await page.getByRole('button', { name: 'Normals' }).click();
  await expect(page.locator('input[name=boss]:checked')).toHaveCount(10);
  await expect(page.getByLabel('Everdark Gladius (Tricephalos)')).not.toBeChecked();
  for (let i = 0; i < 10; i++) {
    await page.getByRole('button', { name: 'Re-roll' }).click();
    await expect(page.getByTestId('json')).toContainText('"everdark": false');
  }
});

test('reveals the Nightlord, then the version', async ({ page }) => {
  await page.goto(page_url);
  await page.getByRole('button', { name: 'None', exact: true }).click();
  await page.getByLabel('Everdark Fulghor (Darkdrift Knight)').check();
  await expect(page.getByTestId('revealed')).toHaveCount(0);
  await page.getByRole('button', { name: 'Reveal Nightlord' }).click();
  await expect(page.getByTestId('revealed')).toHaveText('Fulghor (Darkdrift Knight)');
  await page.getByRole('button', { name: 'Reveal version' }).click();
  await expect(page.getByTestId('revealed')).toHaveText('Fulghor (Darkdrift Knight), Everdark');
  await expect(page.getByRole('button', { name: /^Reveal/ })).toHaveCount(0);
  // A new roll hides it again.
  await page.getByRole('button', { name: 'Re-roll' }).click();
  await expect(page.getByTestId('revealed')).toHaveCount(0);
});

test('Depth uses the game odds and shows each boss chance', async ({ page }) => {
  await page.goto(page_url);
  await expect(page.getByTestId('chance-8')).toHaveText('5.6%'); // 1 in 18 at Normal
  await page.selectOption('select[name=depth]', '3');
  await expect(page.getByTestId('chance-8')).toHaveText('10.5%');
  await expect(page.getByTestId('chance-8e')).toHaveText('5.6%');
  await expect(page.getByTestId('chance-9')).toHaveText('11.3%');
  await page.selectOption('select[name=depth]', '1');
  await expect(page.getByTestId('chance-0e')).toHaveText('0.0%');
  await expect(page.getByTestId('chance-0')).toHaveText('10.1%');
  for (let i = 0; i < 10; i++) {
    await page.getByRole('button', { name: 'Re-roll' }).click();
    await expect(page.getByTestId('json')).toContainText('"everdark": false');
  }
});

test('keeps the choices in the URL across a reload', async ({ page }) => {
  await page.goto(page_url);
  await page.selectOption('select[name=depth]', '4');
  await page.getByRole('button', { name: 'None', exact: true }).click();
  await page.getByLabel('Everdark Libra (Equilibrious Beast)').check();
  await page.selectOption('select[name=map]', '3');
  await page.selectOption('select[name=event]', 'none');
  const hash = new URL(page.url()).hash;
  expect(hash).toMatch(/^#[A-Za-z0-9_-]+$/);
  expect(hash).not.toContain('depth');

  await page.reload();
  await expect(page.locator('select[name=depth]')).toHaveValue('4');
  await expect(page.locator('select[name=map]')).toHaveValue('3');
  await expect(page.locator('select[name=event]')).toHaveValue('none');
  await expect(page.locator('input[name=boss]:checked')).toHaveCount(1);
  await expect(page.getByLabel('Everdark Libra (Equilibrious Beast)')).toBeChecked();

  // Opening a different saved URL in the same tab applies it.
  await page.goto(page_url);
  await expect(page.locator('select[name=depth]')).toHaveValue('normal');
  await page.goto(`${page_url}${hash}`);
  await expect(page.locator('select[name=depth]')).toHaveValue('4');
});
