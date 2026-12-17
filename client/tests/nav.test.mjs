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

test("musicTrackFor maps each of the 9 rooms to its own bundled file", () => {
  // Keyed by the client system id (app.js SYSTEM_INFO). The Mega
  // Drive room id is "genesis" even though its file kept the
  // master's megadrive.ogg name (PR #33 review, M1).
  const expected = {
    nes: "audio/nes.ogg",
    snes: "audio/snes.ogg",
    gba: "audio/gba.ogg",
    n64: "audio/n64.ogg",
    gamecube: "audio/gamecube.ogg",
    ps1: "audio/ps1.ogg",
    ps2: "audio/ps2.ogg",
    xbox360: "audio/xbox360.ogg",
    genesis: "audio/megadrive.ogg",
  };
  for (const [id, file] of Object.entries(expected)) {
    assert.equal(RetroNav.musicTrackFor(id), file, id + " -> " + file);
  }
  assert.equal(new Set(Object.values(expected)).size, 9, "no two rooms share a track");
});

test("every system id the client knows has a track (regression: genesis was silent)", () => {
  // Mirrors the SYSTEM_INFO keys in app.js. If a system is added
  // there, this list must gain it too — with a track or an explicit
  // silent expectation below.
  const knownIds = ["xbox360", "snes", "gba", "ps1", "ps2", "n64", "genesis", "nes", "gamecube"];
  for (const id of knownIds) {
    assert.ok(RetroNav.musicTrackFor(id), id + " must not stay silent by accident");
  }
  assert.equal(RetroNav.musicTrackFor("genesis"), "audio/megadrive.ogg");
  // Explicit silent expectations: ids outside the known list.
  for (const id of ["atari2600", "megadrive", "sega-genesis"]) {
    assert.equal(RetroNav.musicTrackFor(id), null, id + " stays silent on purpose");
  }
});

test("musicTrackFor stays silent for systems without a track", () => {
  assert.equal(RetroNav.musicTrackFor("atari2600"), null);
  assert.equal(RetroNav.musicTrackFor(""), null);
  assert.equal(RetroNav.musicTrackFor(null), null);
  assert.equal(RetroNav.musicTrackFor(undefined), null);
});

test("normalizeMusicSettings defaults, clamps and survives garbage", () => {
  assert.deepEqual(RetroNav.normalizeMusicSettings({}), { musicOn: true, musicVolume: 50 });
  assert.deepEqual(RetroNav.normalizeMusicSettings(null), { musicOn: true, musicVolume: 50 });
  assert.deepEqual(RetroNav.normalizeMusicSettings("junk"), { musicOn: true, musicVolume: 50 });
  assert.deepEqual(
    RetroNav.normalizeMusicSettings({ musicOn: false, musicVolume: 75 }),
    { musicOn: false, musicVolume: 75 });
  assert.deepEqual(
    RetroNav.normalizeMusicSettings({ musicOn: "off", musicVolume: 250 }),
    { musicOn: true, musicVolume: 100 });
  assert.deepEqual(
    RetroNav.normalizeMusicSettings({ musicVolume: -10 }),
    { musicOn: true, musicVolume: 0 });
  assert.deepEqual(
    RetroNav.normalizeMusicSettings({ musicVolume: 33.6 }),
    { musicOn: true, musicVolume: 34 });
});

test("music settings round-trip through the profile store shape", () => {
  // What app.js saves: normalize -> JSON (localStorage) -> normalize.
  const saved = RetroNav.normalizeMusicSettings({ musicOn: false, musicVolume: 25 });
  const restored = RetroNav.normalizeMusicSettings(JSON.parse(JSON.stringify(saved)));
  assert.deepEqual(restored, { musicOn: false, musicVolume: 25 });
  assert.equal(RetroNav.musicGain(restored), 0, "off means silent whichever the volume");
});

test("nextVolumeStep steps through the scale and wraps", () => {
  assert.equal(RetroNav.nextVolumeStep(0), 25);
  assert.equal(RetroNav.nextVolumeStep(25), 50);
  assert.equal(RetroNav.nextVolumeStep(50), 75);
  assert.equal(RetroNav.nextVolumeStep(75), 100);
  assert.equal(RetroNav.nextVolumeStep(100), 0, "past the top wraps to the first step");
  assert.equal(RetroNav.nextVolumeStep(33), 50, "off-step values snap up");
  assert.equal(RetroNav.nextVolumeStep(-5), 0);
});

test("musicGain is the volume percentage, or 0 when off", () => {
  assert.equal(RetroNav.musicGain({ musicOn: true, musicVolume: 50 }), 0.5);
  assert.equal(RetroNav.musicGain({ musicOn: true, musicVolume: 100 }), 1);
  assert.equal(RetroNav.musicGain({ musicOn: true, musicVolume: 0 }), 0);
  assert.equal(RetroNav.musicGain({ musicOn: false, musicVolume: 80 }), 0);
  assert.equal(RetroNav.musicGain({}), 0.5, "defaults: on at 50");
});

test("loadErrorCopy phrases the actionable states in pairing words only", () => {
  assert.deepEqual(RetroNav.loadErrorCopy("token_missing"), {
    title: "Connect to your server",
    text: "Not paired yet, pair with the server in Settings. " +
      "The server window shows a one-time pairing code.",
    action: "settings",
  });
  assert.deepEqual(RetroNav.loadErrorCopy("unauthorized"), {
    title: "Pairing expired or invalid",
    text: "Pairing expired or invalid, pair again with a new code in Settings.",
    action: "settings",
  });
  assert.deepEqual(RetroNav.loadErrorCopy("unavailable"), {
    title: "Pairing is disabled on this server",
    text: "Pairing is disabled on this server. " +
      "Use Advanced sign-in in Settings if the server owner gave you a sign-in value.",
    action: "settings",
  });
  // No sign-in-secret wording reaches the screen through any copy.
  for (const kind of ["token_missing", "unauthorized", "unavailable"]) {
    const copy = RetroNav.loadErrorCopy(kind);
    assert.ok(!/\btoken\b/i.test(copy.title + " " + copy.text), kind + " must not name it");
  }
  // Other states keep app.js's own phrasing (unreachable, generic).
  assert.equal(RetroNav.loadErrorCopy("unreachable"), null);
  assert.equal(RetroNav.loadErrorCopy("server_error"), null);
  assert.equal(RetroNav.loadErrorCopy(null), null);
});

test("pairErrorKind matches the real pair_server failure messages (#158)", () => {
  assert.equal(RetroNav.pairErrorKind("server URL must look like http://192.168.1.10:3000"), "invalid_url");
  assert.equal(RetroNav.pairErrorKind("pairing code must be 8 digits (like the server printed, e.g. 4821-7730)"), "invalid_code");
  assert.equal(RetroNav.pairErrorKind("Too many wrong pairing codes: the server locked pairing for a few minutes. Wait, then try the code printed by the server."), "rate_limited");
  assert.equal(RetroNav.pairErrorKind("Pairing expired or invalid, pair again with a new code (401). Restart the server to print a new code, then try again."), "unauthorized");
  assert.equal(RetroNav.pairErrorKind("Pairing is disabled on this server (503). Use Advanced sign-in in Settings if the server owner gave you a sign-in value."), "unavailable");
  assert.equal(RetroNav.pairErrorKind("Cannot reach the server at http://192.168.2.4:8080. Is retro-hub-server running?"), "unreachable");
  assert.equal(RetroNav.pairErrorKind("Pairing failed: not found on the server (404)."), "not_found");
  assert.equal(RetroNav.pairErrorKind("Pairing failed: server answered 500 Internal Server Error."), "server_error");
  assert.equal(RetroNav.pairErrorKind("cannot read pairing response: bad json"), "bad_response");
  assert.equal(RetroNav.pairErrorKind("server answered pairing without a sign-in value"), "bad_response");
  assert.equal(RetroNav.pairErrorKind("anything else"), "server_error");
});

test("loadErrorScreen names the cause and offers Retry + Settings for paired failures (#158)", () => {
  for (const kind of ["unauthorized", "unavailable", "unreachable", "server_error", "bad_response", "not_found", "config_error", "wat"]) {
    const screen = RetroNav.loadErrorScreen(kind, "detail");
    assert.ok(screen.title.length > 0, `${kind} has a title`);
    assert.ok(screen.text.length > 0, `${kind} explains the cause`);
    assert.deepEqual(screen.actions, ["retry", "settings"], `${kind} offers both actions`);
    assert.ok(["retry", "settings"].includes(screen.primary), `${kind} has a primary`);
    assert.ok(!/\btoken\b/i.test(screen.title + " " + screen.text), `${kind} avoids token wording`);
  }
  assert.equal(RetroNav.loadErrorScreen("unreachable", "Cannot reach the server at http://x:3000. Is retro-hub-server running?").title, "Cannot reach the server");
  assert.match(RetroNav.loadErrorScreen("unreachable", "Cannot reach the server at http://x:3000. Is retro-hub-server running?").text, /^Tried http:\/\/x:3000/);
  assert.equal(RetroNav.loadErrorScreen("unauthorized", "").title, "Pairing expired or invalid");
  assert.equal(RetroNav.loadErrorScreen("unauthorized", "").primary, "settings");
  assert.equal(RetroNav.loadErrorScreen("server_error", "Could not load the library: server answered 500.").title, "Server error");
  assert.match(RetroNav.loadErrorScreen("server_error", "Could not load the library: server answered 500.").text, /500/);
  assert.equal(RetroNav.loadErrorScreen("bad_response", "cannot read game list: bad json").title, "Unexpected response from the server");
  assert.equal(RetroNav.loadErrorScreen("config_error", "cannot find config folder").title, "Could not read settings");
  const missing = RetroNav.loadErrorScreen("token_missing", "");
  assert.equal(missing.title, "Not paired");
  assert.deepEqual(missing.actions, ["settings"]);
});

test("padLayout names PlayStation and Xbox pads, generic otherwise (#81)", () => {
  assert.equal(RetroNav.padLayout({ id: "Wireless Controller (STANDARD GAMEPAD Vendor: 054c)" }), "playstation", "Sony vendor id names a bare Wireless Controller");
  assert.equal(RetroNav.padLayout({ id: "Xbox Wireless Controller (Bluetooth LE)" }), "xbox", "Bluetooth Xbox is not PlayStation");
  assert.equal(RetroNav.padLayout({ id: "Xbox Elite Controller (045e:0b13)" }), "xbox", "Microsoft vendor id 045e");
  assert.equal(RetroNav.padLayout({ id: "045e:028e" }), "xbox");
  assert.equal(RetroNav.padLayout({ id: "Xbox-360 Controller" }), "xbox", "hyphenated Xbox name");
  assert.equal(RetroNav.padLayout({ id: "Wireless Controller" }), "generic", "ambiguous bare name falls back");
  assert.equal(RetroNav.hintMode({ last: "gamepad", pads: [{ id: "Xbox Wireless Controller", connected: true }] }), "xbox", "mocked Xbox Bluetooth drives Xbox hints");
  assert.equal(RetroNav.padLayout({ id: "DualSense Wireless Controller" }), "playstation");
  assert.equal(RetroNav.padLayout({ id: "Xbox 360 Controller (XInput STANDARD GAMEPAD)" }), "xbox");
  assert.equal(RetroNav.padLayout({ id: "Some Arcade Stick", mapping: "standard" }), "generic", "unknown layout falls back");
  assert.equal(RetroNav.padLayout(null), "generic");
  assert.equal(RetroNav.padLayout({}), "generic");
});

test("hintMode follows the last deliberate input, never an idle pad (#81)", () => {
  const ps = { id: "DualSense", connected: true };
  const xb = { id: "Xbox Controller", connected: true };
  // No deliberate input yet: a connected pad names the hints, else keyboard.
  assert.equal(RetroNav.hintMode({ last: null, pads: [ps] }), "playstation");
  assert.equal(RetroNav.hintMode({ last: null, pads: [] }), "keyboard");
  // Keyboard/mouse win over a connected but idle controller.
  assert.equal(RetroNav.hintMode({ last: "keyboard", pads: [ps] }), "keyboard");
  assert.equal(RetroNav.hintMode({ last: "mouse", pads: [xb] }), "mouse");
  // Deliberate pad input uses the first connected pad's layout.
  assert.equal(RetroNav.hintMode({ last: "gamepad", pads: [ps, xb] }), "playstation");
  assert.equal(RetroNav.hintMode({ last: "gamepad", pads: [xb] }), "xbox");
  assert.equal(RetroNav.hintMode({ last: "gamepad", pads: [{ id: "Mystery", connected: true }] }), "generic");
  // Unplug while gamepad was last: fall back to keyboard, not a stale layout.
  assert.equal(RetroNav.hintMode({ last: "gamepad", pads: [null, { id: "DualSense", connected: false }] }), "keyboard");
  assert.equal(RetroNav.hintMode({}), "keyboard");
});

test("letter index visibility threshold is 8 games (#93)", () => {
  const games = (n) => Array.from({ length: n }, (_, i) => ({ title: "Game " + i }));
  assert.equal(RetroNav.letterIndexVisible(0), false);
  assert.equal(RetroNav.letterIndexVisible(7), false, "7 games hides the index");
  assert.equal(RetroNav.letterIndexVisible(8), true, "8 games shows it");
  assert.equal(RetroNav.letterIndexVisible(9), true);
  assert.equal(RetroNav.letterIndexVisible(games(7).length), false);
  assert.equal(RetroNav.letterIndexVisible(games(8).length), true);
  assert.equal(RetroNav.LETTER_KEYS.length, 27, "A-Z plus the # bucket");
  assert.equal(RetroNav.LETTER_KEYS[26], "#");
});

test("letterOfTitle and presentLetters bucket titles, empty letters absent (#93)", () => {
  assert.equal(RetroNav.letterOfTitle("Halo 3"), "H");
  assert.equal(RetroNav.letterOfTitle("  halo"), "H");
  assert.equal(RetroNav.letterOfTitle("1942"), "#");
  assert.equal(RetroNav.letterOfTitle(""), "#");
  assert.equal(RetroNav.letterOfTitle(null), "#");
  assert.equal(RetroNav.letterOfTitle("Éclair"), "#", "non A-Z initials bucket into #");
  const games = [{ title: "Halo" }, { title: "braid" }, { title: "1942" }, { title: "Halo 2" }];
  assert.deepEqual(RetroNav.presentLetters(games), ["B", "H", "#"], "grid order, empties omitted");
  assert.deepEqual(RetroNav.presentLetters([]), []);
  assert.deepEqual(RetroNav.presentLetters(null), []);
});

test("firstIndexForLetter jumps to the first game of the letter (#93)", () => {
  const games = [{ title: "Zelda" }, { title: "Halo" }, { title: "Halo 2" }, { title: "1942" }];
  assert.equal(RetroNav.firstIndexForLetter(games, "H"), 1);
  assert.equal(RetroNav.firstIndexForLetter(games, "Z"), 0);
  assert.equal(RetroNav.firstIndexForLetter(games, "#"), 3);
  assert.equal(RetroNav.firstIndexForLetter(games, "Q"), -1, "no game, no jump");
  assert.equal(RetroNav.firstIndexForLetter([], "A"), -1);
});

test("moveLetterGrid wraps both axes and skips disabled letters (#93)", () => {
  const all = Array(27).fill(true);
  assert.equal(RetroNav.moveLetterGrid(0, "right", 7, all), 1);
  assert.equal(RetroNav.moveLetterGrid(26, "right", 7, all), 0, "right wraps last to first");
  assert.equal(RetroNav.moveLetterGrid(0, "left", 7, all), 26, "left wraps first to last");
  assert.equal(RetroNav.moveLetterGrid(0, "down", 7, all), 7, "down from A stays in column 0, lands on H");
  // Vertical moves stay in the SAME column (#95 review): a flat
  // +/-7 cycle lands one column over at row edges, so these pins
  // fail if up/down ever flatten again. Grid (7 cols):
  // row0 A-G (0-6), row1 H-N (7-13), row2 O-U (14-20), row3 V-# (21-26).
  assert.equal(RetroNav.moveLetterGrid(0, "up", 7, all), 21, "up from A wraps in column 0 to V, not U");
  assert.equal(RetroNav.moveLetterGrid(2, "up", 7, all), 23, "up from C wraps in column 2 to X");
  assert.equal(RetroNav.moveLetterGrid(7, "down", 7, all), 14, "down from H stays in column 0, lands on O");
  assert.equal(RetroNav.moveLetterGrid(26, "down", 7, all), 5, "down from # wraps in column 5 to F, not G");
  assert.equal(RetroNav.moveLetterGrid(20, "down", 7, all), 6, "down from U (column 6): last row has no column 6, wraps to G");
  assert.equal(RetroNav.moveLetterGrid(6, "up", 7, all), 20, "up from G (column 6): last row has no column 6, lands on U");
  assert.equal(RetroNav.moveLetterGrid(3, "sideways", 7, all), 3, "unknown direction stays");
  // Disabled (dimmed, empty) letters are skipped in the step direction.
  const onlyBH = Array(27).fill(false);
  onlyBH[1] = true; // B
  onlyBH[7] = true; // H
  assert.equal(RetroNav.moveLetterGrid(1, "right", 7, onlyBH), 7, "skips C-G empties");
  assert.equal(RetroNav.moveLetterGrid(7, "left", 7, onlyBH), 1, "skips back over empties");
  assert.equal(RetroNav.moveLetterGrid(7, "down", 7, onlyBH), 7, "down from H stays in column 0: B is another column, so H stays");
  assert.equal(RetroNav.moveLetterGrid(1, "down", 7, Array(27).fill(false)), 1, "all disabled stays put");
  // The real 8-game shape: only these letters are enabled, so
  // vertical moves must skip disabled cells in the same column.
  const eight = Array(27).fill(false);
  for (const idx of [0, 1, 2, 7, 15, 19, 21, 26]) eight[idx] = true; // A B C H P T V #
  assert.equal(RetroNav.moveLetterGrid(0, "up", 7, eight), 21, "up from A lands on V in column 0");
  assert.equal(RetroNav.moveLetterGrid(7, "down", 7, eight), 21, "down from H skips O to V in column 0");
  assert.equal(RetroNav.moveLetterGrid(26, "down", 7, eight), 19, "down from # skips F/M to T in column 5");
  assert.equal(RetroNav.moveLetterGrid(2, "up", 7, eight), 2, "up from C: no other enabled letter in column 2, stays");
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

test("launch steps follow the existing progress text (#94)", () => {
  assert.deepEqual(RetroNav.LAUNCH_STEPS, [
    "Preparing",
    "Checking the game files",
    "Opening the emulator",
  ]);
  assert.equal(RetroNav.launchStepFor(null), 0);
  assert.equal(RetroNav.launchStepFor({}), 0);
  assert.equal(RetroNav.launchStepFor({ text: "Getting ready" }), 0);
  assert.equal(RetroNav.launchStepFor({ text: "Downloading, 1 MB of 2 MB" }), 0);
  assert.equal(RetroNav.launchStepFor({ text: "Downloading the Xenia emulator, 1 MB" }), 0);
  assert.equal(RetroNav.launchStepFor({ text: "Checking the files" }), 1);
  assert.equal(RetroNav.launchStepFor({ text: "Checking the files", seenChecking: true }), 1);
  // Any later progress after checking reads as opening.
  assert.equal(RetroNav.launchStepFor({ text: "Opening the emulator", seenChecking: true }), 2);
  assert.equal(RetroNav.launchStepFor({ text: "Ready", seenChecking: true }), 2);
  // A fresh download text after a previous game must not jump steps
  // unless checking was seen on this job.
  assert.equal(RetroNav.launchStepFor({ text: "Downloading, 1 MB of 2 MB", seenChecking: false }), 0);
});

test("notice icons cover every full-screen state, with alert fallback (#94)", () => {
  assert.equal(RetroNav.noticeIconFor("empty"), "folder");
  assert.equal(RetroNav.noticeIconFor("unreachable"), "offline");
  assert.equal(RetroNav.noticeIconFor("token_missing"), "link");
  assert.equal(RetroNav.noticeIconFor("unauthorized"), "lock");
  assert.equal(RetroNav.noticeIconFor("unavailable"), "lock");
  assert.equal(RetroNav.noticeIconFor("loading"), "clock");
  assert.equal(RetroNav.noticeIconFor("error"), "alert");
  assert.equal(RetroNav.noticeIconFor("nonsense"), "alert");
  assert.equal(RetroNav.noticeIconFor(undefined), "alert");
});

test("launch failure copy reassures first and keeps the backend detail (#94)", () => {
  const copy = RetroNav.launchFailureCopy("Xenia executable not found at C:\\x\\xenia.exe");
  // Covers download/verify failures too, not only the emulator spawn (#94 QA Low).
  assert.equal(copy.message, "The game did not start. Your library and saves are safe.");
  assert.equal(copy.detail, "Xenia executable not found at C:\\x\\xenia.exe");
  assert.equal(RetroNav.launchFailureCopy("").detail, "");
  assert.equal(RetroNav.launchFailureCopy(undefined).detail, "");
  assert.equal(RetroNav.launchFailureCopy("  ").detail, "");
});

test("Tab during the modal launch view traps or is ignored, never reaches Settings (#94 QA Medium)", () => {
  // Steps running: nothing focusable, Tab is swallowed.
  assert.equal(RetroNav.launchTabAction({ launchVisible: true, failureOpen: false }), "ignore");
  // Failure view: Tab traps between Try again and Back.
  assert.equal(RetroNav.launchTabAction({ launchVisible: true, failureOpen: true }), "trap");
  // Launch view hidden: the normal Tab -> Settings shortcut applies.
  assert.equal(RetroNav.launchTabAction({ launchVisible: false, failureOpen: false }), null);
  assert.equal(RetroNav.launchTabAction({ launchVisible: false, failureOpen: true }), null);
  assert.equal(RetroNav.launchTabAction({}), null);
  assert.equal(RetroNav.launchTabAction(null), null);
  assert.equal(RetroNav.launchTabAction(undefined), null);
});

test("the visible launch view blocks Settings from every path (#94 QA Medium)", () => {
  assert.equal(RetroNav.settingsBlockedByLaunch(true), true);
  assert.equal(RetroNav.settingsBlockedByLaunch(false), false);
  assert.equal(RetroNav.settingsBlockedByLaunch(undefined), false);
  assert.equal(RetroNav.settingsBlockedByLaunch(null), false);
});

test("normalizeUiSoundSettings defaults on and survives garbage (#98)", () => {
  assert.deepEqual(RetroNav.normalizeUiSoundSettings({}), { uiSoundsOn: true });
  assert.deepEqual(RetroNav.normalizeUiSoundSettings(null), { uiSoundsOn: true });
  assert.deepEqual(RetroNav.normalizeUiSoundSettings("junk"), { uiSoundsOn: true });
  assert.deepEqual(RetroNav.normalizeUiSoundSettings({ uiSoundsOn: false }), { uiSoundsOn: false });
  assert.deepEqual(RetroNav.normalizeUiSoundSettings({ uiSoundsOn: "off" }), { uiSoundsOn: true });
});

test("uiSoundAllowed needs the setting on and a first input (#98)", () => {
  // No sound before the first user input, whatever the setting.
  assert.equal(RetroNav.uiSoundAllowed({ uiSoundsOn: true }, false), false);
  assert.equal(RetroNav.uiSoundAllowed({}, false), false);
  assert.equal(RetroNav.uiSoundAllowed({ uiSoundsOn: true }, undefined), false);
  // After that input the setting decides.
  assert.equal(RetroNav.uiSoundAllowed({ uiSoundsOn: true }, true), true);
  assert.equal(RetroNav.uiSoundAllowed({}, true), true, "default profile is on");
  assert.equal(RetroNav.uiSoundAllowed({ uiSoundsOn: false }, true), false, "off stays silent");
  assert.equal(RetroNav.uiSoundAllowed({ uiSoundsOn: false }, false), false);
});

test("ui sound specs are short, quiet and distinct per kind (#98)", () => {
  const seen = [];
  for (const kind of ["move", "confirm", "back"]) {
    const spec = RetroNav.uiSoundSpec(kind);
    assert.ok(Array.isArray(spec) && spec.length > 0, kind + " has tones");
    for (const tone of spec) {
      assert.ok(tone.freq > 0 && tone.freq < 2000, kind + " freq sane");
      assert.ok(tone.durationMs > 0 && tone.durationMs <= 100, kind + " tone stays short");
      assert.ok(tone.delayMs >= 0 && tone.delayMs < 200, kind + " delay sane");
      assert.ok(tone.gain > 0 && tone.gain <= 0.1, kind + " volume stays low");
    }
    seen.push(spec.map((t) => t.freq).join(">"));
  }
  assert.equal(new Set(seen).size, 3, "move/confirm/back do not share a sound");
  assert.equal(RetroNav.uiSoundSpec("unknown"), null, "unknown kinds stay silent");
  assert.equal(RetroNav.uiSoundSpec(""), null);
  // Callers get copies: mutating a spec must not poison the next click.
  const spec = RetroNav.uiSoundSpec("move");
  spec[0].freq = 1;
  assert.notEqual(RetroNav.uiSoundSpec("move")[0].freq, 1);
});

test("relativeDayText words the day boundaries (#105)", () => {
  const now = new Date(2026, 11, 12, 15, 0, 0).getTime(); // local afternoon
  const at = (y, m, d, h = 9) => Math.floor(new Date(y, m, d, h).getTime() / 1000);
  assert.equal(RetroNav.relativeDayText(at(2026, 11, 12), now), "Today");
  assert.equal(RetroNav.relativeDayText(at(2026, 11, 11, 23), now), "Yesterday");
  assert.equal(RetroNav.relativeDayText(at(2026, 11, 10), now), "2 days ago");
  assert.equal(RetroNav.relativeDayText(at(2026, 10, 20), now), "22 days ago");
  assert.equal(RetroNav.relativeDayText(at(2026, 10, 12), now), "Nov 2026");
  assert.equal(RetroNav.relativeDayText(at(2025, 0, 3), now), "Jan 2025");
});

test("saveCountText singular, plural and unknown (#105)", () => {
  assert.equal(RetroNav.saveCountText(1), "1 save");
  assert.equal(RetroNav.saveCountText(0), "0 saves");
  assert.equal(RetroNav.saveCountText(5), "5 saves");
  assert.equal(RetroNav.saveCountText(undefined), null, "unknown stays absent");
  assert.equal(RetroNav.saveCountText(null), null);
  assert.equal(RetroNav.saveCountText(NaN), null);
  assert.equal(RetroNav.saveCountText(-1), null);
});

test("menuRowAfter steps and clamps like the cache dialog (#105)", () => {
  assert.equal(RetroNav.menuRowAfter(0, "down", 3), 1);
  assert.equal(RetroNav.menuRowAfter(1, "right", 3), 2);
  assert.equal(RetroNav.menuRowAfter(2, "down", 3), 2, "clamped at the end, no wrap");
  assert.equal(RetroNav.menuRowAfter(0, "up", 3), 0);
  assert.equal(RetroNav.menuRowAfter(2, "left", 3), 1);
  assert.equal(RetroNav.menuRowAfter(-1, "down", 3), 1, "no focus clamps to row 0, then steps like moveCache");
  assert.equal(RetroNav.menuRowAfter(0, "down", 0), -1);
});

test("gameInformationRows shows only fields the client has (#105)", () => {
  const full = RetroNav.gameInformationRows(
    { genre: "Shooter", year: 2007, developer: "Bungie", hash_state: "done", sha256: "ab12cd" },
    { systemName: "Xbox 360", sizeText: "6.8 GB", here: true, lastPlayedText: "2 days ago", savesText: "3 saves" },
  );
  assert.deepEqual(full, [
    ["System", "Xbox 360"],
    ["Size", "6.8 GB"],
    ["Status", "On this device"],
    ["Hash", "Checked on server"],
    ["Genre", "Shooter"],
    ["Released", "2007"],
    ["Developer", "Bungie"],
    ["Last played", "2 days ago"],
    ["Saves", "3 saves"],
  ]);
  // Server-only game: status flips, deferred hash is honest, and
  // every missing field (metadata, saves, size) does not appear.
  const sparse = RetroNav.gameInformationRows(
    { hash_state: "deferred" },
    { systemName: "SNES", here: false },
  );
  assert.deepEqual(sparse, [
    ["System", "SNES"],
    ["Status", "On the server"],
    ["Hash", "Not checked yet"],
  ]);
  // Unknowns stay absent: no cached knowledge, no hash state,
  // no saves text -> no Status/Hash/Saves rows at all.
  const bare = RetroNav.gameInformationRows({}, {});
  assert.deepEqual(bare, []);
  const unknownHash = RetroNav.gameInformationRows({ hash_state: "something-else" }, { here: null });
  assert.deepEqual(unknownHash, [], "unrecognized hash state is not invented into words");
  // QA (#105): hash_state done with NO sha256 stored must not
  // claim "Checked on server" — it reads as not checked yet,
  // and a blank sha256 string counts as no hash too.
  const doneNoHash = RetroNav.gameInformationRows(
    { hash_state: "done", sha256: null },
    { systemName: "SNES", here: true },
  );
  assert.deepEqual(doneNoHash, [
    ["System", "SNES"],
    ["Status", "On this device"],
    ["Hash", "Not checked yet"],
  ]);
  const doneBlankHash = RetroNav.gameInformationRows({ hash_state: "done", sha256: "  " }, {});
  assert.deepEqual(doneBlankHash, [["Hash", "Not checked yet"]]);
});

test("ui sound settings round-trip through the profile store shape (#98)", () => {
  const saved = RetroNav.normalizeUiSoundSettings({ uiSoundsOn: false });
  const restored = RetroNav.normalizeUiSoundSettings(JSON.parse(JSON.stringify(saved)));
  assert.deepEqual(restored, { uiSoundsOn: false });
  assert.equal(RetroNav.uiSoundAllowed(restored, true), false, "a saved off survives a restart");
});

test("download actions by state (#104): A pauses/resumes, X cancels/clears", () => {
  assert.equal(RetroNav.downloadActionFor("downloading", "primary"), "pause");
  assert.equal(RetroNav.downloadActionFor("paused", "primary"), "resume");
  assert.equal(RetroNav.downloadActionFor("cancelled", "primary"), "resume");
  assert.equal(RetroNav.downloadActionFor("failed", "primary"), "resume");
  assert.equal(RetroNav.downloadActionFor("waiting", "primary"), null, "waiting has not started; Play starts it");
  assert.equal(RetroNav.downloadActionFor("done", "primary"), null);
  assert.equal(RetroNav.downloadActionFor("waiting", "secondary"), "cancel");
  assert.equal(RetroNav.downloadActionFor("downloading", "secondary"), "cancel");
  assert.equal(RetroNav.downloadActionFor("paused", "secondary"), "cancel");
  assert.equal(RetroNav.downloadActionFor("cancelled", "secondary"), "clear");
  assert.equal(RetroNav.downloadActionFor("done", "secondary"), "clear");
  assert.equal(RetroNav.downloadActionFor("failed", "secondary"), "clear");
  assert.equal(RetroNav.downloadActionFor("nope", "primary"), null);
  assert.equal(RetroNav.downloadActionFor("done", "sideways"), null);
});

test("download state labels and summary (#104)", () => {
  for (const [state, label] of Object.entries(RetroNav.DOWNLOAD_STATE_LABELS)) {
    assert.equal(RetroNav.downloadStateLabel(state), label);
  }
  assert.equal(RetroNav.downloadStateLabel("waiting"), "Waiting");
  assert.equal(RetroNav.downloadStateLabel("bogus"), null);
  assert.equal(RetroNav.downloadSummary([]), "");
  assert.equal(RetroNav.downloadSummary(null), "");
  assert.equal(
    RetroNav.downloadSummary([{ state: "done" }, { state: "failed" }]),
    "",
    "finished entries do not count",
  );
  assert.equal(
    RetroNav.downloadSummary([
      { state: "downloading" }, { state: "downloading" }, { state: "waiting" },
      { state: "paused" }, { state: "done" },
    ]),
    "2 downloading · 1 waiting · 1 paused",
  );
});

test("downloads refresh throttle: due at the window edge, not inside it (#108)", () => {
  assert.equal(RetroNav.DOWNLOAD_REFRESH_MS, 250);
  assert.equal(RetroNav.downloadRefreshDue(0, 1000), true, "never refreshed yet is due");
  assert.equal(RetroNav.downloadRefreshDue(null, 1000), true, "missing stamp is due");
  assert.equal(RetroNav.downloadRefreshDue(1000, 1000), false, "same instant is not due");
  assert.equal(RetroNav.downloadRefreshDue(1000, 1249), false, "inside the window is not due");
  assert.equal(RetroNav.downloadRefreshDue(1000, 1250), true, "at the window edge is due");
  assert.equal(RetroNav.downloadRefreshDue(1000, 9000), true, "well past the window is due");
  assert.equal(RetroNav.downloadRefreshDue(1000, 500), false, "clock skew backwards is not due");
});

test("local user list normalization keeps only name+color pairs (#79 slice 8)", () => {
  assert.deepEqual(RetroNav.normalizeUsers(null, 6), []);
  assert.deepEqual(RetroNav.normalizeUsers("junk", 6), []);
  assert.deepEqual(
    RetroNav.normalizeUsers([
      { name: "  Maria  ", color: 2 },
      { name: "", color: 1 },
      { name: "NoColor" },
      { name: "Wrap", color: 8 },
      { name: "Bad", color: -3 },
      { name: "Float", color: 1.9 },
      "junk",
      null,
      { color: 3 },
    ], 6),
    [
      { name: "Maria", color: 2 },
      { name: "NoColor", color: 0 },
      { name: "Wrap", color: 2 },
      { name: "Bad", color: 0 },
      { name: "Float", color: 1 },
    ],
  );
  assert.equal(
    RetroNav.normalizeUsers([{ name: "averyveryverylongname", color: 0 }], 6)[0].name.length,
    16,
    "names cap at the profile's 16 chars",
  );
  assert.equal(RetroNav.clampedUserIndex(0, 3), 0);
  assert.equal(RetroNav.clampedUserIndex(2, 3), 2);
  assert.equal(RetroNav.clampedUserIndex(9, 3), 2, "past the end clamps to the last user");
  assert.equal(RetroNav.clampedUserIndex(-1, 3), 0);
  assert.equal(RetroNav.clampedUserIndex("x", 3), 0);
  assert.equal(RetroNav.clampedUserIndex(1, 0), 0, "empty list has index 0 by convention");
});

test("adding a user appends name+color only and refuses duplicates (#79 slice 8)", () => {
  const start = [{ name: "Player 1", color: 0 }];
  assert.deepEqual(
    RetroNav.withUserAdded(start, "  Maria ", 3, 6),
    [{ name: "Player 1", color: 0 }, { name: "Maria", color: 3 }],
  );
  assert.deepEqual(start, [{ name: "Player 1", color: 0 }], "input list is not mutated");
  assert.equal(RetroNav.withUserAdded(start, "Player 1", 0, 6), null, "exact duplicate refused");
  assert.deepEqual(
    RetroNav.withUserAdded(start, "Player 1", 1, 6),
    [{ name: "Player 1", color: 0 }, { name: "Player 1", color: 1 }],
    "same name in another color is a different profile",
  );
  assert.equal(RetroNav.withUserAdded(start, "   ", 1, 6), null, "empty name refused");
  assert.equal(RetroNav.withUserAdded(start, "", 1, 6), null);
});

test("pairing form helpers: URL rule, XXXX-XXXX mask and error extraction (#158)", () => {
  assert.equal(RetroNav.isValidServerUrl("http://127.0.0.1:3000"), true);
  assert.equal(RetroNav.isValidServerUrl(" https://retro.example/lan "), true, "trimmed");
  assert.equal(RetroNav.isValidServerUrl("192.168.2.4:8080"), false, "no scheme");
  assert.equal(RetroNav.isValidServerUrl("http://"), false, "no host");
  assert.equal(RetroNav.isValidServerUrl("http://a b:3000"), false, "whitespace");
  assert.equal(RetroNav.isValidServerUrl("ftp://192.168.2.4"), false, "only http(s)");
  assert.equal(RetroNav.isValidServerUrl(""), false);

  assert.equal(RetroNav.formatPairingCode("4821"), "4821");
  assert.equal(RetroNav.formatPairingCode("48217730"), "4821-7730");
  assert.equal(RetroNav.formatPairingCode("4821-7730"), "4821-7730");
  assert.equal(RetroNav.formatPairingCode("48 21 77 30"), "4821-7730", "spaces and pasted separators dropped");
  assert.equal(RetroNav.formatPairingCode("482177309999"), "4821-7730", "never more than 8 digits");
  assert.equal(RetroNav.formatPairingCode("ab12cd34ef56gh78"), "1234-5678", "letters dropped");
  assert.equal(RetroNav.formatPairingCode("4821-"), "4821", "backspacing the hyphen keeps 4 digits");

  assert.equal(RetroNav.pairingCodeDigits("4821-7730"), "48217730");
  assert.equal(RetroNav.isPairingCodeComplete("4821-7730"), true);
  assert.equal(RetroNav.isPairingCodeComplete("4821"), false);

  assert.equal(
    RetroNav.pairingErrorStatus("Pairing expired or invalid, pair again with a new code (401)."),
    "401",
  );
  assert.equal(RetroNav.pairingErrorStatus("Pairing failed: server answered 500 Internal Server Error."), "500");
  assert.equal(RetroNav.pairingErrorStatus("Pairing failed: not found on the server (404)."), "404");
  assert.equal(RetroNav.pairingErrorStatus("anything else"), "");
  assert.equal(
    RetroNav.pairingErrorUrl("Cannot reach the server at http://192.168.2.4:8080. Is retro-hub-server running?"),
    "http://192.168.2.4:8080",
  );
  assert.equal(RetroNav.pairingErrorUrl("Cannot reach the server at http://127.0.0.1:3000"), "http://127.0.0.1:3000");
  assert.equal(RetroNav.pairingErrorUrl("no url here"), "");
});
