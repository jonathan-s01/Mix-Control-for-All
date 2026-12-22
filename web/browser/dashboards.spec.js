// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// Dashboards in the browser, used as a keyboard or screen reader user would, against the
// fake console. The server resolves each view; these check what the page does with it.

import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import fs from "node:fs";

import { heard, open } from "./helpers.js";

const TRADITIONAL = "#/dash/builtin~traditional-faders~x32-mock";

async function axe(page) {
  const r = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag2aaa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"])
    .analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.help}: ${v.nodes[0].html} ${v.nodes[0].failureSummary}`)).toEqual([]);
  const wide = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  expect(wide, "nothing needs sideways scrolling").toBe(false);
}

test("the dashboards are listed and open", async ({ page }) => {
  await open(page, "#/dashboards");
  await expect(page.getByRole("heading", { level: 1, name: "Dashboards" })).toBeFocused();
  for (const name of ["Traditional faders", "Focus", "Sends on fader", "Scenes and cues", "Surface HUD"]) {
    await expect(page.getByRole("link", { name })).toBeVisible();
  }
  await page.getByRole("link", { name: "Traditional faders" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Traditional faders" })).toBeFocused();
  await expect(page.getByRole("group", { name: "Selected channel" })).toBeVisible();
});

test("traditional faders: a bank of eight, banks, and selecting a channel", async ({ page }) => {
  await open(page, TRADITIONAL, { dashTheme: "high-contrast-dark" });
  const strips = page.locator("[data-strip]");
  await expect(strips).toHaveCount(8);
  await expect(page.locator(".banks-text")).toHaveText("Channels 1 to 8");
  await expect(page.getByRole("group", { name: /Banks, 1 of 4/ })).toBeVisible();
  // Selecting a strip changes the panel on top.
  const name = page.getByRole("group", { name: "Selected channel name" });
  const before = await name.textContent();
  await page.getByRole("button", { name: /^Select channel 3/ }).click();
  await expect(page.getByRole("button", { name: /^Select channel 3/ })).toHaveAttribute("aria-pressed", "true");
  await expect(name).not.toHaveText(before);
  // Next bank shows channels 9 to 16 and says so.
  await page.getByRole("button", { name: "Next bank" }).click();
  await expect(page.locator(".banks-text")).toHaveText("Channels 9 to 16");
  await heard(page, /Channels 9 to 16/);
  await expect(page.getByRole("button", { name: "Previous bank" })).toBeEnabled();
});

test("a fader in a dashboard moves the console", async ({ page }) => {
  await open(page, TRADITIONAL, { dashTheme: "high-contrast-dark" });
  const slider = page.locator("[data-strip='ch/01'] input[type=range]").first();
  await slider.focus();
  const before = await slider.getAttribute("aria-valuetext");
  await page.keyboard.press("PageDown");
  await expect(slider).not.toHaveAttribute("aria-valuetext", before);
});

test("themes change the colours and still pass the checks", async ({ page }) => {
  for (const theme of ["high-contrast-light", "high-contrast-dark", "yellow-on-black"]) {
    await open(page, TRADITIONAL, { dashTheme: theme });
    await expect(page.locator(".dash")).toBeVisible();
    await axe(page);
    await page.evaluate(() => localStorage.clear());
  }
  await open(page, TRADITIONAL, { dashTheme: "high-contrast-light" });
  const light = await page.locator(".dash").evaluate((e) => getComputedStyle(e).backgroundColor);
  await page.getByLabel("Theme").selectOption({ label: "High contrast, white on black" });
  await expect.poll(() => page.locator(".dash").evaluate((e) => getComputedStyle(e).backgroundColor)).not.toBe(light);
});

test("every built-in dashboard draws", async ({ page }) => {
  await open(page, "#/dashboards", { dashTheme: "high-contrast-dark" });
  for (const id of ["focus", "sends-on-fader", "scenes", "hud"]) {
    await page.evaluate((i) => (location.hash = `#/dash/builtin~${i}~x32-mock`), id);
    await expect(page.locator(".dash")).toBeVisible();
    await expect(page.locator(".dn").first()).toBeVisible();
    await axe(page);
  }
});

test("sends on fader: choosing a bus changes the sends", async ({ page }) => {
  await open(page, "#/dash/builtin~sends-on-fader~x32-mock", { dashTheme: "high-contrast-dark" });
  const bus = page.getByRole("group", { name: "Mix bus" });
  await bus.getByRole("button", { name: "Bus 2" }).click();
  await expect(bus.getByRole("button", { name: "Bus 2" })).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("[data-strip]").first()).toBeVisible();
});

test("a saved dashboard file, with a rule", async ({ page }) => {
  fs.mkdirSync("test-results/data/dashboards", { recursive: true });
  const file = {
    version: 1,
    id: "rule-test",
    name: "Rule test",
    theme: "high-contrast-dark",
    screens: [
      {
        id: "main",
        name: "Main",
        views: [
          {
            id: "a",
            title: "First",
            root: {
              id: "root",
              kind: "stack",
              children: [
                { id: "always", kind: "label", label: "Always shown" },
                {
                  id: "level",
                  kind: "display",
                  label: "Channel 1 level",
                  bind: { targets: ["x32-mock:ch/01/mix/fader"] },
                  rules: [{ when: "1 == 1", then: [{ announce: "Rule fired" }] }],
                },
              ],
            },
          },
          { id: "b", title: "Second", root: { id: "root", kind: "stack", children: [{ id: "x", kind: "label", label: "Second view" }] } },
        ],
      },
    ],
  };
  fs.writeFileSync("test-results/data/dashboards/rule-test.json", JSON.stringify(file));
  fs.writeFileSync("test-results/data/dashboards/broken.json", "{");
  await open(page, "#/dashboards");
  await page.getByRole("link", { name: "Rule test" }).click();
  await expect(page.getByText("Always shown")).toBeVisible();
  await heard(page, /Rule fired/);
  // Views are a list of buttons that say which one is showing.
  await page.getByRole("button", { name: "Second" }).click();
  await expect(page.getByText("Second view")).toBeVisible();
  await expect(page.getByRole("button", { name: "Second" })).toHaveAttribute("aria-pressed", "true");
});

test("a dashboard that does not exist says so", async ({ page }) => {
  await open(page, "#/dash/file~missing.json");
  await expect(page.getByRole("alert").filter({ hasText: "no dashboard file called missing.json" })).toBeVisible();
});

test("the EQ and compressor are graphs with a spoken summary and a slider for the chosen band", async ({ page }) => {
  await open(page, TRADITIONAL, { dashTheme: "high-contrast-dark" });
  const eq = page.getByRole("slider", { name: "Equaliser" });
  await expect(eq).toBeVisible();
  // The console reads its settings at a gentle pace, so the numbers can take a while to arrive.
  await expect(eq).toHaveAttribute("aria-valuetext", /EQ (on|off), 4 bands\. Band 1, .*hertz.*Adjusting band 1/, { timeout: 60_000 });
  await expect(page.locator("svg.graph-svg").first()).toHaveAttribute("aria-hidden", "true");
  // Keys move the chosen band, and choosing another band says which.
  const before = await eq.getAttribute("aria-valuetext");
  await eq.focus();
  await page.keyboard.press("]");
  await expect(eq).toHaveAttribute("aria-valuetext", /Adjusting band 2/);
  await heard(page, /Band 2/);
  await page.keyboard.press("ArrowUp");
  await expect.poll(() => eq.getAttribute("aria-valuetext")).not.toBe(before);
  // Each band has its own controls, so nothing needs the graph.
  await page.getByText("Band 1, edit").click();
  await expect(page.getByRole("slider", { name: /Gain|gain/ }).first()).toBeVisible();
  const comp = page.getByRole("slider", { name: "Compressor" });
  await expect(comp).toHaveAttribute("aria-valuetext", /^Compressor (on|off), threshold/, { timeout: 60_000 });
  await comp.focus();
  await page.keyboard.press("ArrowDown");
  await axe(page);
});
