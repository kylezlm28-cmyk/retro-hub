"use strict";

// Pure navigation/visual helpers for the console-style library
// (issue #18). No DOM access here: app.js owns rendering and input
// events, this file only computes indices, tile art data, and
// gamepad edge detection, so it is unit-testable under Node
// (client/tests/nav.test.mjs) and in the browser as RetroNav.

(function (global) {
  function clampIndex(index, count) {
    if (count <= 0) return -1;
    return Math.max(0, Math.min(count - 1, index));
  }

  // Move a focus index along the single-row carousel (issue #18
  // redo). Left/right step by one and WRAP around both ends, like
  // a console carousel; up/down mirror left/right so either axis
  // on a stick or arrow cluster browses the same row.
  function move(index, dir, count) {
    if (count <= 0) return -1;
    const i = clampIndex(index < 0 ? 0 : index, count);
    switch (dir) {
      case "left":
      case "up":
        return (i - 1 + count) % count;
      case "right":
      case "down":
        return (i + 1) % count;
      default:
        return i;
    }
  }

  // Deterministic sober palette slot for a generated tile.
  function tileColorIndex(title, paletteSize) {
    let sum = 0;
    const text = String(title || "");
    for (let i = 0; i < text.length; i++) sum += text.charCodeAt(i);
    return paletteSize > 0 ? sum % paletteSize : 0;
  }

  // "Halo 3" -> "H3", "Gears of War 2" -> "GO", "" -> "?"
  function initials(title) {
    const words = String(title || "")
      .split(/\s+/)
      .filter((w) => /[A-Za-z0-9]/.test(w));
    if (words.length === 0) return "?";
    let out = words[0].charAt(0).toUpperCase();
    if (words.length > 1) out += words[1].charAt(0).toUpperCase();
    return out;
  }

  // Stick axis with hysteresis: engages past 0.5, releases below 0.35.
  function axisActive(value, wasActive) {
    const magnitude = Math.abs(value || 0);
    return wasActive ? magnitude > 0.35 : magnitude > 0.5;
  }

  // One gamepad button entry, normalized to a plain boolean.
  // Real Gamepad.buttons entries are GamepadButton objects
  // ({pressed, value, touched}) and are always truthy, so they
  // must be read via .pressed; booleans/numbers (stored previous
  // state, test fakes) are tolerated as-is.
  function buttonPressed(entry) {
    if (entry == null) return false;
    if (typeof entry === "object") {
      if ("pressed" in entry) return !!entry.pressed;
      if ("value" in entry) return entry.value > 0;
      return false;
    }
    if (typeof entry === "number") return entry > 0;
    return !!entry;
  }

  // Rising-edge detection for a gamepad button across polls.
  function edgePressed(prevButtons, buttons, index) {
    const now = buttonPressed(buttons && buttons[index]);
    const before = buttonPressed(prevButtons && prevButtons[index]);
    return now && !before;
  }

  // Group games by the system they belong to (issue #24): only
  // systems that actually have games appear. Systems named in
  // `order` come first in that order; unknown ids follow, sorted
  // by id. Games inside a system are newest-played first, using
  // the caller's playedAt(game) timestamp (seconds, 0 = never).
  function groupSystems(games, order, playedAt) {
    const played = typeof playedAt === "function" ? playedAt : (g) => g.last_played_unix || 0;
    const rank = (id) => {
      const i = (order || []).indexOf(id);
      return i >= 0 ? i : (order || []).length;
    };
    const groups = new Map();
    for (const game of games || []) {
      if (!groups.has(game.system_id)) groups.set(game.system_id, []);
      groups.get(game.system_id).push(game);
    }
    return Array.from(groups, ([id, list]) => ({
      id,
      games: list.slice().sort((a, b) => played(b) - played(a)),
    })).sort((a, b) => rank(a.id) - rank(b.id) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  }

  // Index of the system whose newest game was played most recently
  // (0 when there are no systems or nothing was ever played).
  function lastPlayedSystemIndex(systems, playedAt) {
    const played = typeof playedAt === "function" ? playedAt : (g) => (g && g.last_played_unix) || 0;
    let best = 0;
    (systems || []).forEach((s, i) => {
      const bestGame = systems[best] && systems[best].games[0];
      if (s.games[0] && played(s.games[0]) > (bestGame ? played(bestGame) : 0)) best = i;
    });
    return best;
  }

  // Screen state rules for the picker/library focus (issue #32),
  // kept DOM-free so app.js applies exactly what the tests cover.
  //
  // Which system keeps the focus when the list refreshes: on the
  // picker the focused system (sysIndex) wins — even if a library
  // was opened before — while inside a library the open system
  // (activeSystem) wins. Returns null when there is nothing to keep.
  function keptSystemId(state) {
    const { screen, systems, sysIndex, activeSystem } = state || {};
    if (screen === "systems") {
      const sys = (systems || [])[sysIndex];
      return sys ? sys.id : null;
    }
    return activeSystem || null;
  }

  // Entering a screen: the picker owns no open library, so landing
  // there clears the opened system and its games — whichever path
  // got there (B/Esc, the top-bar Systems button, a stale-library
  // fallback). Other screens leave the state untouched.
  function clearedForScreen(state, name) {
    if (name !== "systems") return { ...state };
    return { ...state, activeSystem: null, currentGames: [] };
  }

  const RetroNav = {
    clampIndex,
    move,
    tileColorIndex,
    initials,
    axisActive,
    buttonPressed,
    edgePressed,
    groupSystems,
    lastPlayedSystemIndex,
    keptSystemId,
    clearedForScreen,
  };

  if (typeof module !== "undefined" && module.exports) {
    module.exports = RetroNav;
  }
  global.RetroNav = RetroNav;
})(typeof window !== "undefined" ? window : globalThis);
