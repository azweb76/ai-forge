// The console's end-to-end test: a real browser against `forge serve` with the console, a
// `forge agent` on the host runner, and a shell script as the agent. e2e/setup.ts starts them.
import { defineConfig, devices } from "@playwright/test";

const port = Number(process.env.FORGE_E2E_PORT ?? 18741);

export default defineConfig({
  testDir: "e2e",
  globalSetup: "./e2e/setup.ts",
  globalTeardown: "./e2e/teardown.ts",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 120_000,
  expect: { timeout: 30_000 },
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
});
