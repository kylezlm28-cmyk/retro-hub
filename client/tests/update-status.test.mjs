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
    updateCurrentEl: el(),
    updateStateEl: el(),
    updateNotesEl: el(),
    updateDownloadBtn: el(),
    updateBtn: el(),
    updateProgressEl: el(),
    updateDetailEl: el(),
    updateCandidate: null,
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
  assert.equal(s.updateBtn.hidden, true, label + ": top-bar icon hidden");
}

test("a later current check clears a stale download error and progress (#90)", () => {
  const s = rig();
  stale(s);
  s.__render({ state: "current", currentVersion: "0.1.0" });
  assert.equal(s.updateStateEl.textContent, "Up to date");
  assertCleared(s, "current");
});

test("the unavailable branch clears detail, progress and notes too (#90)", () => {
  const s = rig();
  stale(s);
  s.__render({ state: "unavailable" });
  assert.equal(s.updateStateEl.textContent, "Couldn't check");
  assertCleared(s, "unavailable");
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
