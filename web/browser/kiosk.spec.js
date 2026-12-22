// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// Kiosk mode for wall panels, against the fake console.

import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

import { heard, open } from "./helpers.js";

async function startKiosk(page, { seconds = "0", dim = true } = {}) {
  await open(page, "#/kiosk", { dashTheme: "high-contrast-dark" });
  await page.getByLabel("Dashboard", { exact: true }).selectOption({ label: "Traditional faders" });
  await page.getByLabel("Seconds idle before returning home").fill(seconds);
  const box = page.getByLabel("Dim the screen when idle");
  if ((await box.isChecked()) !== dim) await box.click();
  await page.getByLabel("PIN to leave kiosk mode").fill("2468");
  await page.getByRole("button", { name: "Start kiosk mode" }).click();
  await expect(page.locator("body")).toHaveClass(/kiosk/);
}

test("a PIN is needed, and it must be digits", async ({ page }) => {
  await open(page, "#/kiosk");
  await page.getByLabel("PIN to leave kiosk mode").fill("12");
  await page.getByRole("button", { name: "Start kiosk mode" }).click();
  await expect(page.getByRole("alert").filter({ hasText: "4 to 12 digits" })).toBeVisible();
  await expect(page.locator("body")).not.toHaveClass(/kiosk/);
});

test("kiosk mode shows only its dashboard, and leaving needs the PIN", async ({ page }) => {
  await startKiosk(page);
  await expect(page.getByRole("navigation", { name: "Screens" })).toBeHidden();
  await expect(page.locator(".dash")).toBeVisible();
  // Going somewhere else comes straight back.
  await page.evaluate(() => (location.hash = "#/settings"));
  await expect(page.locator(".dash")).toBeVisible();
  expect(await page.evaluate(() => location.hash)).toContain("#/dash/builtin~traditional-faders");
  // It survives a reload.
  await page.reload();
  await expect(page.locator(".dash")).toBeVisible();
  await expect(page.locator("body")).toHaveClass(/kiosk/);
  // Touch targets are at least 56 points.
  const small = await page.locator(".dash button:visible").evaluateAll((bs) => bs.filter((b) => b.getBoundingClientRect().height < 55).length);
  expect(small).toBe(0);
  await page.getByRole("button", { name: "Leave kiosk mode" }).click();
  await page.getByLabel("PIN").fill("0000");
  await page.keyboard.press("Enter");
  await heard(page, /not right/);
  await expect(page.locator("body")).toHaveClass(/kiosk/);
  await page.getByRole("button", { name: "Leave kiosk mode" }).click();
  await page.getByLabel("PIN").fill("2468");
  await page.keyboard.press("Enter");
  await expect(page.locator("body")).not.toHaveClass(/kiosk/);
  await expect(page.getByRole("heading", { level: 1, name: "Settings" })).toBeVisible();
});

test("idle dims the panel and returns home; the waking touch does nothing else", async ({ page }) => {
  await startKiosk(page, { seconds: "2" });
  await page.getByRole("button", { name: /^Select channel 3/ }).click();
  await expect(page.getByRole("button", { name: /^Select channel 3/ })).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("body")).toHaveClass(/dim/, { timeout: 6000 });
  // Touching a button while dim wakes the panel and does not press it.
  await page.getByRole("button", { name: /^Select channel 5/ }).dispatchEvent("pointerdown");
  await expect(page.locator("body")).not.toHaveClass(/dim/);
  await expect(page.getByRole("button", { name: /^Select channel 5/ })).toHaveAttribute("aria-pressed", "false");
});

test("kiosk mode passes the automatic checks", async ({ page }) => {
  await startKiosk(page);
  const r = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag2aaa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"]).analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.nodes[0].html}`)).toEqual([]);
});
