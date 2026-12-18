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
  };
  vm.createContext(sandbox);
  vm.runInContext(fnText + "\nthis.__render = renderUpdateStatus;", sandbox);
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

test("language repaint keeps a downloaded path visible and skips an in-flight reset (#171, #185)", () => {
  const start = js.indexOf("function repaintUpdateForLanguage() {");
  const end = js.indexOf("\n}\n", start);
  assert.ok(start >= 0 && end > start, "repaintUpdateForLanguage found in app.js");
  const repaintFn = js.slice(start, end + 3);
  const applyFn = js.slice(js.indexOf("function applyLanguage() {"), js.indexOf("function setAppLanguage(lang) {"));
  assert.ok(applyFn.includes("repaintUpdateForLanguage();"), "applyLanguage repaints update copy");
  const rig = () => {
    let renders = 0;
    const s = {
      t: (key, vars) => I18n.t(key, vars),
      lastUpdateStatus: {
        state: "available",
        currentVersion: "0.1.0",
        candidate: { version: "0.2.0", tag: "v0.2.0", installerName: "setup.exe", notes: "fixes" },
      },
      updateDownloadInFlight: false,
      downloadedUpdate: { tag: "v0.2.0", path: "C:\\Users\\Ana\\Downloads\\RetroHub.exe" },
      updateInstallBtn: el(),
      updateDetailEl: el(),
      getRenders: () => renders,
      renderUpdateStatus() {
        renders += 1;
        s.updateDetailEl.textContent = "";
        s.updateDetailEl.hidden = true;
      },
    };
    vm.createContext(s);
    vm.runInContext(repaintFn + "\nthis.__repaint = repaintUpdateForLanguage;", s);
    return s;
  };
  // Language switch with the installer already downloaded: the path
  // detail must be visible again after renderUpdateStatus clears it.
  const downloaded = rig();
  downloaded.updateDetailEl.hidden = true;
  downloaded.__repaint();
  assert.equal(downloaded.getRenders(), 1, "downloaded status re-rendered");
  assert.equal(
    downloaded.updateDetailEl.textContent,
    I18n.t("update.downloadedDetail", { path: downloaded.downloadedUpdate.path }),
  );
  assert.equal(downloaded.updateDetailEl.hidden, false, "downloaded path visible");
  // Language switch mid-download: no render that would zero/hide the
  // progress bar; detail shows the localized downloading label.
  const inFlight = rig();
  inFlight.updateDownloadInFlight = true;
  inFlight.updateDetailEl.hidden = false;
  inFlight.updateDetailEl.textContent = "Baixando 1 MB de 2 MB";
  inFlight.__repaint();
  assert.equal(inFlight.getRenders(), 0, "in-flight status not reset");
  assert.equal(inFlight.updateDetailEl.textContent, I18n.t("update.downloading"));
  assert.equal(inFlight.updateDetailEl.hidden, false, "in-flight detail stays visible");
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
