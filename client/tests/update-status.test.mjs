// renderUpdateStatus stale-detail clearing (issue #90).
// Run: node --test client/tests/update-status.test.mjs
// Extracts the shipped function from app.js and runs it against
// stub elements: after a failed download, a later check must
// not leave the old error text or progress bar behind.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import vm from "node:vm";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const I18n = require("../src/i18n.js");
I18n.setLang("en");
const here = dirname(fileURLToPath(import.meta.url));
const js = readFileSync(join(here, "..", "src", "app.js"), "utf8");
const start = js.indexOf("function renderUpdateStatus(status) {");
const end = js.indexOf("\n}\n", start);
assert.ok(start >= 0 && end > start, "renderUpdateStatus found in app.js");
const fnText = js.slice(start, end + 3);
const repaintStart = js.indexOf("function repaintUpdateStatus() {");
const repaintEnd = js.indexOf("\n}\n", repaintStart);
assert.ok(repaintStart >= 0 && repaintEnd > repaintStart, "repaintUpdateStatus found in app.js");
const repaintText = js.slice(repaintStart, repaintEnd + 3);

function el() {
  return { textContent: "", hidden: false, value: 0, dataset: {}, setAttribute() {} };
}
function rig() {
  const sandbox = {
    t: (key, vars) => I18n.t(key, vars),
    updateCurrentEl: el(),
    updateStateEl: el(),
    updateNotesEl: el(),
    updateDownloadBtn: el(),
    updateInstallBtn: el(),
    updateBtn: el(),
    updateProgressEl: el(),
    updateDetailEl: el(),
    updateCandidate: null,
    downloadedUpdate: null,
    lastUpdateStatus: null,
    lastUpdateProgress: null,
    updateDownloadInFlight: false,
    formatSize: (n) => Math.round(n / 1048576) + " MB",
  };
  vm.createContext(sandbox);
  vm.runInContext(fnText + "\n" + repaintText + "\nthis.__render = renderUpdateStatus; this.__repaint = repaintUpdateStatus;", sandbox);
  return sandbox;
}
function stale(s) {
  s.updateDetailEl.textContent = "Could not download or verify: boom";
  s.updateDetailEl.hidden = false;
  s.updateProgressEl.hidden = false;
  s.updateProgressEl.value = 42;
  s.updateNotesEl.textContent = "old notes";
  s.updateNotesEl.hidden = false;
}
function assertCleared(s, label) {
  assert.equal(s.updateDetailEl.textContent, "", label + ": detail text cleared");
  assert.equal(s.updateDetailEl.hidden, true, label + ": detail hidden");
  assert.equal(s.updateProgressEl.value, 0, label + ": progress reset");
  assert.equal(s.updateProgressEl.hidden, true, label + ": progress hidden");
  assert.equal(s.updateNotesEl.textContent, "", label + ": notes text cleared");
  assert.equal(s.updateNotesEl.hidden, true, label + ": notes hidden");
  assert.equal(s.updateDownloadBtn.hidden, true, label + ": download hidden");
  assert.equal(s.updateInstallBtn.hidden, true, label + ": install hidden (#35 slice 2)");
  assert.equal(s.updateBtn.hidden, true, label + ": top-bar icon hidden");
}

test("a later current check clears a stale download error and progress (#90)", () => {
  const s = rig();
  stale(s);
  s.__render({ state: "current", currentVersion: "0.1.0" });
  assert.equal(s.updateStateEl.textContent, "Up to date");
  assertCleared(s, "current");
});

test("the unavailable branch clears progress/notes and offers the manual download address (#35, #108)", () => {
  const s = rig();
  stale(s);
  s.__render({ state: "unavailable" });
  assert.equal(s.updateStateEl.textContent, "Couldn't check");
  assert.equal(s.updateNotesEl.textContent, "", "unavailable: notes text cleared");
  assert.equal(s.updateNotesEl.hidden, true, "unavailable: notes hidden");
  assert.equal(s.updateProgressEl.value, 0, "unavailable: progress reset");
  assert.equal(s.updateProgressEl.hidden, true, "unavailable: progress hidden");
  assert.equal(s.updateDownloadBtn.hidden, true, "unavailable: download hidden");
  assert.equal(s.updateBtn.hidden, true, "unavailable: top-bar icon hidden");
  // No dead end: the old error text is replaced by the releases
  // address as plain text (no URL opener exists in the client).
  assert.equal(
    s.updateDetailEl.textContent,
    "Download manually: https://github.com/kylezlm28-cmyk/retro-hub/releases",
  );
  assert.equal(s.updateDetailEl.hidden, false, "unavailable: manual address visible");
});

test("the available branch still offers the candidate", () => {
  const s = rig();
  s.__render({
    state: "available",
    currentVersion: "0.1.0",
    candidate: { version: "0.2.0", tag: "v0.2.0", installerName: "setup.exe", notes: "fixes" },
  });
  assert.equal(s.updateStateEl.textContent, "Version 0.2.0 available");
  assert.equal(s.updateNotesEl.textContent, "fixes");
  assert.equal(s.updateNotesEl.hidden, false);
  assert.equal(s.updateDownloadBtn.hidden, false);
  assert.equal(s.updateBtn.hidden, false);
  assert.equal(s.updateBtn.dataset.state, "available");
});

test("a newly found version clears a stale download error and progress (#108)", () => {
  const s = rig();
  stale(s);
  s.__render({
    state: "available",
    currentVersion: "0.1.0",
    candidate: { version: "0.2.0", tag: "v0.2.0", installerName: "setup.exe", notes: "fixes" },
  });
  assert.equal(s.updateDetailEl.textContent, "", "available: stale error text cleared");
  assert.equal(s.updateDetailEl.hidden, true, "available: stale error hidden");
  assert.equal(s.updateProgressEl.value, 0, "available: stale progress reset");
  assert.equal(s.updateProgressEl.hidden, true, "available: stale progress hidden");
  assert.equal(s.updateDownloadBtn.hidden, false, "available: download still offered");
});

test("a language switch in About keeps a verified download's path row visible (#185 review)", () => {
  const s = rig();
  s.lastUpdateStatus = {
    state: "available",
    currentVersion: "0.1.0",
    candidate: { version: "0.2.0", tag: "v0.2.0", installerName: "setup.exe", notes: "fixes" },
  };
  s.downloadedUpdate = { tag: "v0.2.0", path: "C:\\Users\\ana\\Downloads\\RetroHub-setup.exe" };
  s.updateInstallBtn.hidden = false;
  s.updateProgressEl.value = 100;
  s.updateProgressEl.hidden = false;
  s.updateDetailEl.hidden = false;
  I18n.setLang("pt-BR");
  try {
    s.__repaint();
    assert.match(s.updateDetailEl.textContent, /Baixada e verificada por checksum\. Instalador: C:\\Users\\ana\\Downloads\\RetroHub-setup\.exe/);
    assert.equal(s.updateDetailEl.hidden, false, "path row stays visible after the switch");
    assert.equal(s.updateProgressEl.value, 100, "completed progress stays full");
    assert.equal(s.updateProgressEl.hidden, false, "completed progress stays visible");
    assert.equal(s.updateInstallBtn.hidden, false, "Install now stays offered");
    s.__repaint();
    assert.equal(s.updateDetailEl.hidden, false, "repeated switch keeps the row visible");
  } finally {
    I18n.setLang("en");
  }
});

test("a language switch during an update download keeps the progress bar and byte counts (#185 review)", () => {
  const s = rig();
  s.lastUpdateStatus = {
    state: "available",
    currentVersion: "0.1.0",
    candidate: { version: "0.2.0", tag: "v0.2.0", installerName: "setup.exe", notes: "fixes" },
  };
  s.updateDownloadInFlight = true;
  s.updateInstallBtn.hidden = true;
  s.updateProgressEl.value = 42;
  s.updateProgressEl.hidden = false;
  s.lastUpdateProgress = { downloadedBytes: 5 * 1048576, totalBytes: 10 * 1048576 };
  I18n.setLang("pt-BR");
  try {
    s.__repaint();
    assert.equal(s.updateDetailEl.hidden, false, "progress detail stays visible");
    assert.equal(s.updateDetailEl.textContent, "Baixando atualização, 5 MB de 10 MB…");
    assert.equal(s.updateProgressEl.value, 42, "live progress is not reset to 0");
    assert.equal(s.updateProgressEl.hidden, false, "progress bar stays visible");
    s.lastUpdateProgress = null;
    s.__repaint();
    assert.equal(s.updateDetailEl.textContent, "Baixando…", "before the first progress event the initial label is localized");
  } finally {
    I18n.setLang("en");
  }
  assert.ok(js.includes("  repaintUpdateStatus();\n}"), "applyLanguage delegates the update repaint to the state-preserving helper");
  assert.ok(js.includes("    lastUpdateProgress = p;\n"), "progress events remember the last byte counts for language switches");
});
