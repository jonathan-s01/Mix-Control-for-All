// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import { expect } from "@playwright/test";

/** Opens the page, pairs with the test server's fixed code, and goes to an address. */
export async function open(page, where = "", settings = {}, { admin = false } = {}) {
  await page.addInitScript(([s, admin]) => {
    localStorage.setItem("switchboard-settings", JSON.stringify(s));
    // The test server starts with this device already paired as an admin (playwright.config.js).
    if (admin) localStorage.setItem("switchboard-pairing", JSON.stringify({ clientId: "web-admin-test", token: "admin-test-token" }));
    // Keeps everything the live regions say, since their text is removed again.
    window.said = [];
    document.addEventListener("DOMContentLoaded", () => {
      for (const id of ["polite", "urgent"]) {
        new MutationObserver((ms) => {
          for (const m of ms) for (const n of m.addedNodes) window.said.push([id, n.textContent]);
        }).observe(document.getElementById(id), { childList: true });
      }
    });
  }, [settings, admin]);
  await page.goto("/");
  if (!admin) {
    await page.getByLabel("Pairing code").fill("123456");
    await page.getByRole("button", { name: "Pair", exact: true }).click();
  }
  await expect(page.getByRole("heading", { level: 1, name: "Devices" })).toBeFocused();
  if (where) {
    await page.evaluate((w) => (location.hash = w), where);
    await expect(page.getByRole("heading", { level: 1 })).not.toHaveText("Devices");
  }
}

/** Waits until a live region has said some text, or something that matches a pattern. */
export async function heard(page, text, region) {
  await expect
    .poll(() => page.evaluate(() => window.said))
    .toEqual(expect.arrayContaining([[region ?? expect.any(String), expect.stringMatching(text)]]));
}
