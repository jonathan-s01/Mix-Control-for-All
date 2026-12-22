// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import assert from "node:assert/strict";
import test from "node:test";

import { prefixes, scopeFor } from "../js/snapshots.js";

test("prefixes are split on commas and lines and trimmed", () => {
  assert.deepEqual(prefixes(" bus/ , ch/01\nmain/ ,, "), ["bus/", "ch/01", "main/"]);
  assert.deepEqual(prefixes("  "), []);
});

test("an empty scope means everything", () => {
  assert.equal(scopeFor("", false), undefined);
  assert.deepEqual(scopeFor("bus/", false), { prefixes: ["bus/"] });
  assert.deepEqual(scopeFor("", true), { names: true });
  assert.deepEqual(scopeFor("bus/", true), { prefixes: ["bus/"], names: true });
});
