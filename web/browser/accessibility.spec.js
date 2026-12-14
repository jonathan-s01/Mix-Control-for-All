// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// Automatic checks of every kind of screen, in light and dark, on a computer and a phone.
// They find missing names, bad contrast and the like. They do not replace listening to it.

import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

import { open } from "./helpers.js";

async function check(page) {
  const r = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag2aaa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"])
    .analyze();
  const found = r.violations.map((v) => `${v.id}: ${v.help}: ${v.nodes[0].html} ${v.nodes[0].failureSummary}`);
  expect(found).toEqual([]);
  const wide = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  expect(wide, "nothing needs sideways scrolling").toBe(false);
}

const SCREENS = {
  devices: "",
  device: "#/x32-mock",
  inputs: "#/x32-mock/inputs",
  "mute groups": "#/x32-mock/mute-groups",
  sends: "#/x32-mock/sends-bus-01",
  scenes: "#/x32-mock/scenes",
  strip: "#/x32-mock/strip/ch%2F01",
  settings: "#/settings",
  messages: "#/messages",
};

for (const colorScheme of ["light", "dark"]) {
  test.describe(colorScheme, () => {
    test.use({ colorScheme });

    test("pairing", async ({ page }) => {
      await page.goto("/");
      await expect(page.getByLabel("Pairing code")).toBeVisible();
      await check(page);
    });

    for (const [name, where] of Object.entries(SCREENS)) {
      test(name, async ({ page }) => {
        await open(page, where);
        await check(page);
      });
    }

    test("compact strips", async ({ page }) => {
      await open(page, SCREENS.inputs, { compact: true });
      await check(page);
    });

    test("typing a value", async ({ page }) => {
      await open(page, SCREENS.inputs);
      await page.getByRole("button", { name: /type a value/ }).first().click();
      await page.getByRole("textbox").fill("x");
      await page.keyboard.press("Enter");
      await check(page);
    });
  });
}

test("every slider and button has its own name", async ({ page }) => {
  await open(page, SCREENS.inputs);
  const names = await page.evaluate(() =>
    [...document.querySelectorAll("main button, main input")].map((e) => e.getAttribute("aria-label") ?? e.textContent),
  );
  // The value inside a typing button differs, and its words name the control.
  const repeated = names.filter((n, i) => names.indexOf(n) !== i);
  expect(repeated).toEqual([]);
});
