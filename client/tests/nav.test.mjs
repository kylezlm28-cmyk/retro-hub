// Unit tests for the pure navigation helpers (client/src/nav.js).
// Run: node --test client/tests/nav.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const RetroNav = require("../src/nav.js");

test("move steps left/right and stops at the ends", () => {
  assert.equal(RetroNav.move(0, "left", 6, 3), 0);
  assert.equal(RetroNav.move(0, "right", 6, 3), 1);
  assert.equal(RetroNav.move(5, "right", 6, 3), 5);
});

test("move steps by rows and stays put without a row beyond", () => {
  assert.equal(RetroNav.move(0, "down", 6, 3), 3);
  assert.equal(RetroNav.move(3, "up", 6, 3), 0);
  assert.equal(RetroNav.move(1, "up", 6, 3), 1, "no row above: stay");
  assert.equal(RetroNav.move(4, "down", 6, 3), 4, "no row below: stay");
  assert.equal(RetroNav.move(4, "down", 5, 3), 4, "ragged last row: stay");
});

test("move handles empty lists and bad starts", () => {
  assert.equal(RetroNav.move(0, "right", 0, 3), -1);
  assert.equal(RetroNav.move(-1, "right", 4, 2), 1);
  assert.equal(RetroNav.clampIndex(99, 4), 3);
  assert.equal(RetroNav.clampIndex(-2, 4), 0);
  assert.equal(RetroNav.clampIndex(0, 0), -1);
});

test("tile art is deterministic and derived from the title only", () => {
  assert.equal(RetroNav.tileColorIndex("Halo 3", 6), RetroNav.tileColorIndex("Halo 3", 6));
  assert.ok(RetroNav.tileColorIndex("Halo 3", 6) >= 0);
  assert.ok(RetroNav.tileColorIndex("Halo 3", 6) < 6);
  assert.equal(RetroNav.initials("Halo 3"), "H3");
  assert.equal(RetroNav.initials("Gears of War 2"), "GO");
  assert.equal(RetroNav.initials("alone"), "A");
  assert.equal(RetroNav.initials(""), "?");
  assert.equal(RetroNav.initials("  --  "), "?");
});

test("gamepad edge detection and stick hysteresis", () => {
  const up = (idxs) => idxs.map((i) => ({ pressed: i }));
  assert.equal(RetroNav.edgePressed(up([0]), up([0, 1]), 1), true);
  assert.equal(RetroNav.edgePressed(up([0, 1]), up([0, 1]), 1), false, "held is not an edge");
  assert.equal(RetroNav.edgePressed(up([1]), up([0]), 1), false, "released is not an edge");
  assert.equal(RetroNav.axisActive(0.6, false), true);
  assert.equal(RetroNav.axisActive(0.4, true), true, "hysteresis holds");
  assert.equal(RetroNav.axisActive(0.2, true), false);
  assert.equal(RetroNav.axisActive(-0.7, false), true);
});
