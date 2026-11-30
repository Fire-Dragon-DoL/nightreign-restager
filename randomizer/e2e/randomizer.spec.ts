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

  await page.getByRole('button', { name: 'None' }).click();
  await page.getByLabel('Harmonia (Balancers)').check();
  await page.selectOption('select[name=map]', '3');
  await page.selectOption('select[name=everdark]', 'everdark');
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
  await page.getByRole('button', { name: 'None' }).click();
  await page.getByLabel('Libra (Equilibrious Beast)').check();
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

test('picks among the checked Nightlords only', async ({ page }) => {
  await page.goto(page_url);
  await page.getByRole('button', { name: 'None' }).click();
  await expect(page.getByTestId('matching')).toHaveText('Select at least one Nightlord.');
  await page.getByLabel('Libra (Equilibrious Beast)').check();
  await page.getByLabel('Maris (Augur)').check();
  await page.getByLabel('Gladius (Tricephalos)').check();
  for (let i = 0; i < 15; i++) {
    await page.getByRole('button', { name: 'Re-roll' }).click();
    await expect(page.getByTestId('nightlord')).toHaveText(/^(Libra|Maris|Gladius) /);
  }
});

test('reveals the Nightlord, then the version', async ({ page }) => {
  await page.goto(page_url);
  await page.getByRole('button', { name: 'None' }).click();
  await page.getByLabel('Fulghor (Darkdrift Knight)').check();
  await page.selectOption('select[name=everdark]', 'everdark');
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
