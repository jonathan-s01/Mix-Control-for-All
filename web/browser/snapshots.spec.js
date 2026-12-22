// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// The Snapshots page and the surface setup page, against the fake console.

import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

import { heard, open } from "./helpers.js";

test("a snapshot can be saved, heard, recalled and deleted", async ({ page }) => {
  await open(page, "#/snapshots", {}, { admin: true });
  await expect(page.getByRole("heading", { level: 1, name: "Snapshots" })).toBeVisible();
  await page.getByRole("button", { name: "Save snapshot" }).click();
  await expect(page.getByRole("alert").filter({ hasText: "Give the snapshot a name" })).toBeVisible();
  await page.getByLabel("Name", { exact: true }).fill("Test show");
  await page.getByLabel("Only these parts, optional").fill("bus/");
  await page.getByRole("button", { name: "Save snapshot" }).click();
  await heard(page, /Saved Test show with/);
  await expect(page.getByRole("button", { name: "Recall Test show" })).toBeVisible();
  await page.getByRole("button", { name: "Hear what Test show would change" }).click();
  await heard(page, /Nothing would change/);
  await page.getByRole("button", { name: "Recall Test show" }).click();
  await expect(page.getByRole("alertdialog")).toContainText("Recall Test show?");
  await page.getByRole("button", { name: "Confirm" }).click();
  await heard(page, /Recalled Test show/);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.getByRole("button", { name: "Delete Test show" }).click();
  await page.getByRole("button", { name: "Confirm" }).click();
  await heard(page, /Deleted Test show/);
  await expect(page.getByRole("button", { name: "Recall Test show" })).toHaveCount(0);
});

test("the setup wizard asks questions, explains mistakes and ends with the mapping", async ({ page }) => {
  await open(page, "#/setup", {}, { admin: true });
  await expect(page.getByLabel("What should this surface be called?")).toBeFocused();
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.getByRole("alert").filter({ hasText: "Give the surface a name" })).toBeVisible();
  await page.getByLabel("What should this surface be called?").fill("Test desk");
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.getByRole("group", { name: "What kind of surface is it?" })).toBeVisible();
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.getByRole("button", { name: "Next" }).click();
  await page.getByLabel("How many faders does it have?").fill("40");
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.getByRole("alert").filter({ hasText: "from 1 to 32" })).toBeVisible();
  await page.getByLabel("How many faders does it have?").fill("8");
  await page.getByRole("button", { name: "Next" }).click();
  // Touch: yes. Master: no. Device and where to speak: the first of each.
  await page.getByRole("button", { name: "Next" }).click();
  await page.getByRole("radio", { name: "No" }).check();
  await page.getByRole("button", { name: "Next" }).click();
  await page.getByRole("button", { name: "Next" }).click();
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.getByRole("group", { name: /Is that right/ })).toBeVisible();
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.getByRole("heading", { name: "Setup finished" })).toBeFocused();
  await expect(page.getByLabel("The surface, as text")).toContainText("surface test-desk");
});
