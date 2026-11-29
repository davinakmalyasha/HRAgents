import { defineConfig } from "@playwright/test";

// Packaged-app tests attach to the real WebView2 over CDP. The launcher script
// starts the release binary and exposes the port; this config deliberately has
// no web server and no browser fixture.
export default defineConfig({
  testDir: "./e2e",
  testMatch: /packaged\.spec\.ts/,
  timeout: 120_000,
  expect: { timeout: 20_000 },
  fullyParallel: false,
  workers: 1,
  trace: "retain-on-failure",
  screenshot: "only-on-failure",
});
