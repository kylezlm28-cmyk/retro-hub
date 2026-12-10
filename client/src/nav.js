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

  // Move a focus index in a grid. Left/right step by one and stop
  // at the ends; up/down step by a row and stay put when there is
  // no row above/below (no wrap, no jump to the last tile).
  function move(index, dir, count, columns) {
    if (count <= 0) return -1;
    const i = clampIndex(index < 0 ? 0 : index, count);
    const cols = Math.max(1, columns || 1);
    let next = i;
    if (dir === "left") next = i - 1;
    else if (dir === "right") next = i + 1;
    else if (dir === "up") next = i - cols >= 0 ? i - cols : i;
    else if (dir === "down") next = i + cols < count ? i + cols : i;
    else return i;
    return clampIndex(next, count);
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

  // Rising-edge detection for a gamepad button across polls.
  function edgePressed(prevButtons, buttons, index) {
    const now = !!(buttons && buttons[index]);
    const before = !!(prevButtons && prevButtons[index]);
    return now && !before;
  }

  const RetroNav = {
    clampIndex,
    move,
    tileColorIndex,
    initials,
    axisActive,
    edgePressed,
  };

  if (typeof module !== "undefined" && module.exports) {
    module.exports = RetroNav;
  }
  global.RetroNav = RetroNav;
})(typeof window !== "undefined" ? window : globalThis);
