// Empty-library and pairing-only Settings copy (client UI).
// Run: node --test client/tests/ui-copy.test.mjs
// These read the shipped page/script as text: the empty state must
// stay inline on the normal home screen, and no visible UI text may
// present a manual sign-in secret as a normal field.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const html = readFileSync(join(here, "..", "src", "index.html"), "utf8");
const js = readFileSync(join(here, "..", "src", "app.js"), "utf8");

test("empty library is an inline hint on the normal home screen, not a full-screen page", () => {
  // The hint lives inside the systems screen (the normal home
  // screen with header, stage/shelf area and hint bar).
  const systems = html.slice(html.indexOf('id="screen-systems"'), html.indexOf('id="screen-library"'));
  assert.ok(systems.includes('id="empty-hint"'), "hint belongs to the systems screen");
  assert.ok(systems.includes("No games on the server yet"), "quiet hint wording");
  assert.ok(systems.includes('id="empty-refresh"'), "hint carries its own Refresh button");
  assert.ok(systems.includes(">Refresh</button>"), "Refresh label");
  // app.js shows it inline instead of swapping in the notice page,
  // and the folder-layout instructions stay out of the main view.
  assert.ok(js.includes("setEmptyLibrary(true)"), "empty answer turns the hint on");
  assert.ok(!js.includes('showNotice("No games yet"'), "no full-screen empty page");
  assert.ok(!js.includes("EMPTY_LIBRARY_TEXT"), "folder layout is not rendered by app.js");
  assert.ok(!systems.includes("library\\xbox360"), "no folder paths on the home screen");
});

test("folder-layout instructions live in Settings, not the main view", () => {
  const pane = html.slice(html.indexOf('data-pane="server"'), html.indexOf('data-pane="storage"'));
  assert.ok(pane.includes("library\\xbox360\\MyGame.iso"), "ISO layout in Settings");
  assert.ok(pane.includes("default.xex"), "folder layout in Settings");
  assert.ok(pane.includes("GOD package"), "GOD layout in Settings");
});

test("Settings leads with Server URL, Pairing code and Pair with server only", () => {
  const pane = html.slice(html.indexOf('data-pane="server"'), html.indexOf('data-pane="storage"'));
  assert.ok(pane.includes("<span>Server URL</span>"), "Server URL row");
  assert.ok(pane.includes("<span>Pairing code</span>"), "Pairing code row");
  assert.ok(pane.includes('id="pair">Pair with server</button>'), "Pair with server button");
  assert.ok(!pane.includes("Server address"), "old label is gone");
  assert.ok(!/<span>Token<\/span>|Manual token/i.test(pane), "no normal sign-in-secret row");
  // The manual entry survives only inside the collapsed Advanced fold.
  const foldAt = pane.indexOf('id="advanced-toggle"');
  const pairAt = pane.indexOf('id="pair"');
  assert.ok(foldAt > pairAt, "Advanced fold sits below Pair with server");
  assert.ok(pane.includes('aria-expanded="false"'), "fold starts closed");
  assert.ok(pane.includes('<div id="advanced-signin" hidden>'), "fold content hidden by default");
  assert.ok(pane.includes("<span>Manual sign-in</span>"), "fold row uses sign-in wording");
  // Its input is empty by default (no value attribute at all).
  const input = html.match(/<input id="manual-signin"[^>]*>/);
  assert.ok(input, "manual sign-in input exists for the override mode");
  assert.ok(!/\bvalue=/.test(input[0]), "manual sign-in input starts empty");
});

test("no visible UI text names a token", () => {
  // The whole shipped page (labels, help texts, comments) is free
  // of the word; internal IPC names in app.js are not UI text.
  assert.ok(!/\btoken\b/i.test(html), "index.html must not mention it");
  assert.ok(!js.includes("rejected the token"), "old 401 wording is gone");
  assert.ok(!js.includes("enter the server token"), "old gate wording is gone");
});

test("focus stays sensible on the empty home screen", () => {
  // Landing focus on Refresh, Down from the shelf reaches it, and
  // Up/Tab/Menu keep Settings reachable through the header.
  assert.ok(js.includes("emptyRefreshBtn.focus()"), "empty state focuses a real control");
  assert.ok(js.includes('emptyLibrary && currentScreen === "systems"'), "Down reaches Refresh only when empty");
  assert.ok(js.includes("emptyRefreshBtn.blur()"), "B/Esc leaves Refresh focus");
});
