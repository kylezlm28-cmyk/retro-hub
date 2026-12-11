// Unit tests for the pure navigation helpers (client/src/nav.js).
// Run: node --test client/tests/nav.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const RetroNav = require("../src/nav.js");

test("move steps left/right like a carousel", () => {
  assert.equal(RetroNav.move(0, "right", 6), 1);
  assert.equal(RetroNav.move(2, "right", 6), 3);
  assert.equal(RetroNav.move(2, "left", 6), 1);
});

test("move wraps around both ends", () => {
  assert.equal(RetroNav.move(0, "left", 6), 5, "left from first wraps to last");
  assert.equal(RetroNav.move(5, "right", 6), 0, "right from last wraps to first");
  assert.equal(RetroNav.move(0, "left", 1), 0, "single item stays");
});

test("move mirrors up/down onto the same row", () => {
  assert.equal(RetroNav.move(0, "down", 6), 1);
  assert.equal(RetroNav.move(0, "up", 6), 5);
  assert.equal(RetroNav.move(3, "down", 6), 4);
  assert.equal(RetroNav.move(3, "up", 6), 2);
});

test("move handles empty lists and bad starts", () => {
  assert.equal(RetroNav.move(0, "right", 0), -1);
  assert.equal(RetroNav.move(-1, "right", 4), 1);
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

test("gamepad edge detection reads GamepadButton objects via .pressed", () => {
  // Real pads: every entry is an object, pressed or not. The first
  // poll (no previous state) must not fire every button at once.
  const pad = (...pressed) => pressed.map((p) => ({ pressed: p, value: p ? 1 : 0, touched: p }));
  assert.equal(RetroNav.edgePressed([], pad(false, false, false), 0), false, "unpressed A on first poll is not an edge");
  assert.equal(RetroNav.edgePressed([], pad(false, false, false), 9), false, "unpressed Menu on first poll is not an edge");
  assert.equal(RetroNav.edgePressed(pad(false), pad(true), 0), true, "fresh press is an edge");
  assert.equal(RetroNav.edgePressed(pad(true), pad(true), 0), false, "held object button is not an edge");
  assert.equal(RetroNav.edgePressed(pad(true), pad(false), 0), false, "released object button is not an edge");
  // Stored previous state is plain booleans; numbers are tolerated too.
  assert.equal(RetroNav.edgePressed([false], pad(true), 0), true);
  assert.equal(RetroNav.edgePressed([true], pad(true), 0), false);
  assert.equal(RetroNav.edgePressed([0], [1], 0), true);
  assert.equal(RetroNav.buttonPressed({ pressed: false }), false);
  assert.equal(RetroNav.buttonPressed({ value: 0.5 }), true);
  assert.equal(RetroNav.buttonPressed(undefined), false);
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
