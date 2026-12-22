// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import { defineConfig, devices } from "@playwright/test";

const port = 8659;

export default defineConfig({
  testDir: "browser",
  // One server and one fake console are shared, so tests take turns.
  workers: 1,
  fullyParallel: false,
  reporter: "list",
  use: { baseURL: `http://127.0.0.1:${port}` },
  projects: [
    { name: "desktop", use: { ...devices["Desktop Chrome"] } },
    { name: "phone", use: { ...devices["Pixel 7"] }, testMatch: /accessibility|dashboards/ },
  ],
  webServer: {
    command: `rm -rf test-results/data && cargo run -q -p sb-server -- --mock --no-mdns --listen 127.0.0.1:${port} --data-dir test-results/data --test-pairing-code 123456`,
    port,
    timeout: 600_000,
    reuseExistingServer: false,
  },
});
