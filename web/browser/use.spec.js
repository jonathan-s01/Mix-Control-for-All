// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// Uses the page as a screen reader or keyboard user would, against the fake console.

import { expect, test } from "@playwright/test";

import { heard, open } from "./helpers.js";

const INPUTS = "#/x32-mock/inputs";
const METER = /, (peak (minus |plus )?\d+|no signal)/;
const strip = (page, id) => page.locator(`[data-strip="${id}"]`);

test("pairing explains mistakes", async ({ page }) => {
  await page.goto("/");
  const code = page.getByLabel("Pairing code");
  await expect(page.getByRole("heading", { level: 1 })).toBeFocused();
  await code.fill("12");
  await page.keyboard.press("Enter");
  await expect(page.locator("#pair-error")).toHaveText("The code has 6 digits.");
  await code.fill("999999");
  await page.keyboard.press("Enter");
  await expect(page.locator("#pair-error")).toContainText("That code is not right");
  await expect(code).toBeFocused();
  await expect(code).toHaveAttribute("aria-invalid", "true");
});

test("remembers the pairing, and forgets it when asked", async ({ page }) => {
  await open(page);
  await page.reload();
  await expect(page.getByRole("heading", { level: 1, name: "Devices" })).toBeVisible();
  await page.getByRole("link", { name: "Settings" }).click();
  await page.getByRole("button", { name: "Forget this pairing" }).click();
  await expect(page.getByLabel("Pairing code")).toBeVisible();
});

test("moving between screens puts focus on the heading", async ({ page }) => {
  await open(page);
  await page.getByRole("main").getByRole("link").first().click();
  await page.getByRole("main").getByRole("link", { name: "Inputs" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Inputs" })).toBeFocused();
  await expect(page).toHaveTitle("Inputs - Switchboard");
  await expect(page.getByRole("navigation").getByRole("link", { name: "Inputs" })).toHaveAttribute("aria-current", "page");
  await page.goBack();
  await expect(page.getByRole("heading", { level: 1, name: "Inputs" })).toHaveCount(0);
});

test("a full strip: level by key, button and typing", async ({ page }) => {
  await open(page, INPUTS);
  const s = strip(page, "ch/02");
  const level = s.getByRole("slider").first();
  const typed = s.getByRole("button", { name: /type a value for .* level/ });
  await typed.click();
  const box = page.getByRole("dialog").getByRole("textbox");
  await expect(box).toBeFocused();
  await box.fill("loud");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog").getByRole("alert")).toHaveText("Enter a level from off to plus 10 dB.");
  await box.fill("-12");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(typed).toBeFocused();
  await expect(level).toHaveAttribute("aria-valuetext", /^minus 12(\.\d)? dB/);
  await heard(page, "minus 12");
  await level.focus();
  await page.keyboard.press("PageUp");
  await expect(level).toHaveAttribute("aria-valuetext", /^minus 9(\.\d)? dB/);
  await page.keyboard.press("End");
  await expect(level).toHaveAttribute("aria-valuetext", /^minus 9(\.\d)? dB/);
  await level.press("Enter");
  await box.fill("off");
  await page.keyboard.press("Enter");
  await expect(level).toHaveAttribute("aria-valuetext", /^off/);
  await page.keyboard.press("ArrowUp");
  await expect(level).toHaveAttribute("aria-valuetext", /^minus (60|59\.\d) dB/);
});

test("mute and pan", async ({ page }) => {
  await open(page, INPUTS);
  const s = strip(page, "ch/03");
  const mute = s.getByRole("button", { name: /^Mute/ });
  const before = await mute.getAttribute("aria-pressed");
  await mute.click();
  await expect(mute).toHaveAttribute("aria-pressed", before === "true" ? "false" : "true");
  const pan = s.getByRole("slider", { name: /pan/i });
  await s.getByRole("button", { name: /type a value for .*pan/i }).click();
  await page.getByRole("dialog").getByRole("textbox").fill("L30");
  await page.keyboard.press("Enter");
  await expect(pan).toHaveAttribute("aria-valuetext", "left 30");
});

test("a compact strip does everything from one slider", async ({ page }) => {
  await open(page, INPUTS, { compact: true });
  await expect(strip(page, "ch/04").getByRole("slider")).toHaveCount(1);
  const level = strip(page, "ch/04").getByRole("slider");
  await level.focus();
  const muted = /muted/.test(await level.getAttribute("aria-valuetext"));
  await page.keyboard.press("m");
  await heard(page, muted ? "unmuted" : "muted");
  if (muted) await expect(level).not.toHaveAttribute("aria-valuetext", /muted/);
  else await expect(level).toHaveAttribute("aria-valuetext", /muted/);
  await page.keyboard.press("s");
  await heard(page, "soloed");
  await page.keyboard.press("r");
  await heard(page, "right 10");
  await page.keyboard.press("j");
  await expect(strip(page, "ch/05").getByRole("slider")).toBeFocused();
  await page.keyboard.press("k");
  await expect(level).toBeFocused();
  await page.keyboard.press("v");
  await heard(page, METER);
});

test("muting the main mix asks first", async ({ page }) => {
  await open(page, "#/x32-mock/main");
  const mute = strip(page, "main/st").getByRole("button", { name: /^Mute/ });
  await mute.click();
  const ask = page.getByRole("alertdialog");
  await expect(ask.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(mute).toHaveAttribute("aria-pressed", "false");
  await expect(mute).toBeFocused();
  await mute.click();
  await ask.getByRole("button", { name: "Confirm" }).click();
  await expect(mute).toHaveAttribute("aria-pressed", "true");
  await mute.click();
  if (await ask.isVisible().catch(() => false)) await ask.getByRole("button", { name: "Confirm" }).click();
});

test("scenes are buttons, confirmed, and say when done", async ({ page }) => {
  await open(page, "#/x32-mock/scenes");
  await page.locator("#content").getByRole("button").first().click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Confirm" }).click();
  await heard(page, "done.", "polite");
});

test("speaks a meter when asked", async ({ page }) => {
  await open(page, INPUTS);
  await strip(page, "ch/01").getByRole("button", { name: /speak peak level/ }).click();
  await heard(page, METER, "polite");
});

test("says when the connection is lost and when it is back", async ({ page }) => {
  await page.routeWebSocket(/.*/, (ws) => {
    ws.connectToServer();
    page.drop = () => ws.close();
  });
  await open(page, INPUTS);
  const level = strip(page, "ch/01").getByRole("slider").first();
  await level.focus();
  await page.drop();
  await heard(page, "Not connected to the server. Trying again.", "urgent");
  await heard(page, "Connected to the server again.");
  await expect(level).toBeFocused();
});

test("another client's change shows here", async ({ page, browser }) => {
  await open(page, INPUTS);
  const other = await (await browser.newContext()).newPage();
  await open(other, INPUTS);
  await strip(page, "ch/06").getByRole("button", { name: /type a value for .* level/ }).click();
  await page.getByRole("dialog").getByRole("textbox").fill("-21");
  await page.keyboard.press("Enter");
  await expect(strip(other, "ch/06").getByRole("slider").first()).toHaveAttribute("aria-valuetext", /^minus 21(\.\d)? dB/);
});
