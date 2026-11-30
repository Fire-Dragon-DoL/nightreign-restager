import { defineConfig } from '@playwright/test';

// E2E tests run against the BUILT page (dist/index.html) opened over file://,
// which is how players use it. Run `pnpm build` first. They use the locally
// installed Google Chrome (channel "chrome").
export default defineConfig({
  testDir: './e2e',
  forbidOnly: !!process.env.CI,
  reporter: 'list',
  use: {
    channel: 'chrome',
    trace: 'retain-on-failure',
  },
});
