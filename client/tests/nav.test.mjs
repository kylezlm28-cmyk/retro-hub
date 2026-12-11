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

test("groupSystems shows only systems that have games, in known order", () => {
  const games = [
    { id: 1, system_id: "gba", last_played_unix: 300 },
    { id: 2, system_id: "xbox360", last_played_unix: 100 },
    { id: 3, system_id: "gba", last_played_unix: 900 },
    { id: 4, system_id: "atari2600", last_played_unix: 50 },
    { id: 5, system_id: "xbox360", last_played_unix: 200 },
  ];
  const systems = RetroNav.groupSystems(games, ["xbox360", "snes", "gba"], (g) => g.last_played_unix || 0);
  // SNES has no games here, so it does not appear; unknown systems
  // follow the known ones.
  assert.deepEqual(systems.map((s) => s.id), ["xbox360", "gba", "atari2600"]);
  // Inside a system: newest played first.
  assert.deepEqual(systems[0].games.map((g) => g.id), [5, 2]);
  assert.deepEqual(systems[1].games.map((g) => g.id), [3, 1]);
  assert.deepEqual(RetroNav.groupSystems([], ["xbox360"], (g) => 0), []);
  assert.deepEqual(RetroNav.groupSystems(null, ["xbox360"], (g) => 0), []);
});

test("keptSystemId: on the picker the focused system wins over a stale open one (#29 Low1)", () => {
  const systems = [{ id: "xbox360" }, { id: "snes" }, { id: "gba" }];
  // Opened Xbox 360, went back, moved focus to SNES: a refresh must
  // keep SNES, not jump back to the previously opened Xbox 360.
  assert.equal(
    RetroNav.keptSystemId({ screen: "systems", systems, sysIndex: 1, activeSystem: "xbox360" }),
    "snes");
  assert.equal(
    RetroNav.keptSystemId({ screen: "systems", systems, sysIndex: 0, activeSystem: null }),
    "xbox360");
  // Inside a library the open system is the one to keep.
  assert.equal(
    RetroNav.keptSystemId({ screen: "library", systems, sysIndex: 1, activeSystem: "gba" }),
    "gba");
  assert.equal(
    RetroNav.keptSystemId({ screen: "library", systems, sysIndex: 0, activeSystem: null }),
    null);
  // Nothing to keep: no systems, or the focus index is out of range.
  assert.equal(
    RetroNav.keptSystemId({ screen: "systems", systems: [], sysIndex: 0, activeSystem: "xbox360" }),
    null);
  assert.equal(
    RetroNav.keptSystemId({ screen: "systems", systems, sysIndex: 9, activeSystem: null }),
    null);
});

test("clearedForScreen clears the open library only when landing on the picker (#32 Low1)", () => {
  const state = { activeSystem: "xbox360", currentGames: [{ id: 1 }, { id: 2 }], other: 7 };
  assert.deepEqual(RetroNav.clearedForScreen(state, "systems"),
    { activeSystem: null, currentGames: [], other: 7 });
  // The quiet refresh-on-focus guard keys off currentGames.length:
  // after clearing, it can no longer fetch/rerender from the picker.
  assert.equal(RetroNav.clearedForScreen(state, "systems").currentGames.length, 0);
  // Library and Settings keep the state as it was.
  assert.deepEqual(RetroNav.clearedForScreen(state, "library"), state);
  assert.deepEqual(RetroNav.clearedForScreen(state, "settings"), state);
  // The input state is not mutated.
  assert.equal(state.activeSystem, "xbox360");
  assert.equal(state.currentGames.length, 2);
});

test("lastPlayedSystemIndex picks the most recently played system", () => {
  const playedAt = (g) => (g && g.last_played_unix) || 0;
  const systems = [
    { id: "xbox360", games: [{ last_played_unix: 100 }] },
    { id: "snes", games: [{ last_played_unix: 900 }, { last_played_unix: 1 }] },
    { id: "gba", games: [{ last_played_unix: 300 }] },
  ];
  assert.equal(RetroNav.lastPlayedSystemIndex(systems, playedAt), 1);
  assert.equal(RetroNav.lastPlayedSystemIndex([], playedAt), 0);
  const never = [{ id: "gba", games: [{}] }];
  assert.equal(RetroNav.lastPlayedSystemIndex(never, playedAt), 0);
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
