// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// The dashboard editor, used from the keyboard and by names, against the fake console. The
// test server starts with one admin device already paired (see playwright.config.js).

import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import fs from "node:fs";

import { heard, open } from "./helpers.js";

const DIR = "test-results/data/dashboards";

async function copyFocus(page, name) {
  await open(page, "#/dashboards", { dashTheme: "high-contrast-dark" }, { admin: true });
  await page.getByRole("button", { name: "Make my own copy of Focus to edit" }).click();
  await page.getByLabel("Name for your copy").fill(name);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { level: 1, name: `Edit ${name}` })).toBeFocused();
}

const row = (page, text) => page.locator(".outline-row", { hasText: text }).first();

test("operators cannot edit", async ({ page }) => {
  await open(page, "#/dashboards");
  await expect(page.getByRole("button", { name: /Make my own copy/ })).toHaveCount(0);
  await page.evaluate(() => (location.hash = "#/edit/anything.json"));
  await expect(page.getByText("Only an admin can edit dashboards")).toBeVisible();
});

test("copy a built-in, change a label, undo, and it is saved", async ({ page }) => {
  await copyFocus(page, "Editor test one");
  const file = `${DIR}/editor-test-one.json`;
  expect(fs.existsSync(file)).toBe(true);
  await row(page, "Channel name").click();
  await expect(page.getByRole("heading", { level: 2, name: "Selected item" })).toBeFocused();
  await page.getByLabel("Label", { exact: true }).fill("Name of the channel");
  await page.getByRole("button", { name: "Set label" }).click();
  await heard(page, /Name of the channel/);
  await expect.poll(() => fs.readFileSync(file, "utf8")).toContain("Name of the channel");
  await expect(row(page, "Name of the channel")).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => fs.readFileSync(file, "utf8")).not.toContain("Name of the channel");
  await expect(page.getByRole("button", { name: "Redo" })).toBeEnabled();
});

test("add an item inside a container and move it", async ({ page }) => {
  await copyFocus(page, "Editor test two");
  await row(page, "stack").first().click();
  await page.getByLabel("Kind of item to add inside").selectOption("label");
  await page.getByLabel("Label of the new item").fill("Hello from the editor");
  await page.getByRole("button", { name: "Add item" }).click();
  await expect(row(page, "Hello from the editor")).toBeVisible();
  await row(page, "Hello from the editor").click();
  await page.getByRole("button", { name: "Move earlier" }).click();
  await heard(page, /position/);
  const file = `${DIR}/editor-test-two.json`;
  expect(fs.readFileSync(file, "utf8")).toContain("Hello from the editor");
});

test("a change that breaks the dashboard is not saved, and says so", async ({ page }) => {
  await copyFocus(page, "Editor test three");
  const file = `${DIR}/editor-test-three.json`;
  const before = fs.readFileSync(file, "utf8");
  await row(page, "toggle Mute").click();
  await page.getByLabel("Label", { exact: true }).fill("");
  await page.getByRole("button", { name: "Set label" }).click();
  await heard(page, /Not saved yet/);
  expect(fs.readFileSync(file, "utf8")).toBe(before);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("The checker found nothing to fix.")).toBeVisible();
});

test("a rule can be added and the dashboard still draws", async ({ page }) => {
  await copyFocus(page, "Editor test four");
  await row(page, "display Channel name").click();
  await page.getByLabel("When", { exact: true }).fill("1 == 1");
  await page.getByRole("button", { name: "Add rule" }).click();
  await expect(page.getByText(/When 1 == 1/)).toBeVisible();
  await page.getByRole("link", { name: "Open this dashboard" }).click();
  await heard(page, /Fired|Rule|announce/i).catch(() => {});
  await expect(page.locator(".dash")).toBeVisible();
});

test("the editor passes the automatic checks", async ({ page }) => {
  await copyFocus(page, "Editor test five");
  await row(page, "fader").first().click();
  const r = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"]).analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.nodes[0].html}`)).toEqual([]);
});
