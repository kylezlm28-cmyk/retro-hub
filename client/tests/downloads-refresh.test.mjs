// Downloads refresh generation guard (issue #114 QA Low).
// Run: node --test client/tests/downloads-refresh.test.mjs
// Extracts the shipped state + schedule/refresh functions from
// app.js and runs them against a controllable list_downloads:
// an older response landing last must not overwrite newer state.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { createRequire } from "node:module";
import vm from "node:vm";

const require = createRequire(import.meta.url);
const RetroNav = require("../src/nav.js");
const here = dirname(fileURLToPath(import.meta.url));
const js = readFileSync(join(here, "..", "src", "app.js"), "utf8");

const stateStart = js.indexOf("let downloadsOpen = false;");
const stateEnd = js.indexOf("const DOWNLOAD_ICONS", stateStart);
const fnStart = js.indexOf("function scheduleDownloadsRefresh()");
const fnEnd = js.indexOf("async function openDownloads()", fnStart);
assert.ok(stateStart >= 0 && stateEnd > stateStart, "downloads state found in app.js");
assert.ok(fnStart >= 0 && fnEnd > fnStart, "schedule/refresh functions found in app.js");
const fnText = js.slice(stateStart, stateEnd) + js.slice(fnStart, fnEnd);

function rig() {
  const pending = [];
  const sandbox = {
    RetroNav,
    setTimeout,
    clearTimeout,
    downloadsErrorEl: { textContent: "", hidden: true },
    renders: 0,
    invoke(cmd) {
      assert.equal(cmd, "list_downloads");
      return new Promise((resolve, reject) => pending.push({ resolve, reject }));
    },
  };
  sandbox.renderDownloads = () => { sandbox.renders += 1; };
  vm.createContext(sandbox);
  vm.runInContext(
    fnText + "\nthis.__refresh = refreshDownloads; this.__jobs = () => downloadsJobs;",
    sandbox,
  );
  return { sandbox, pending };
}

test("an older list_downloads response landing last is dropped (#114 QA Low)", async () => {
  const { sandbox, pending } = rig();
  const first = sandbox.__refresh();
  const second = sandbox.__refresh();
  assert.equal(pending.length, 2, "both refreshes are in flight");
  pending[1].resolve([{ gameId: 2 }]);
  await second;
  assert.deepEqual(sandbox.__jobs(), [{ gameId: 2 }], "newer state applied");
  pending[0].resolve([{ gameId: 1 }]);
  await first;
  assert.deepEqual(sandbox.__jobs(), [{ gameId: 2 }], "stale older response does not overwrite");
  assert.equal(sandbox.renders, 1, "stale response does not re-render");
});

test("a stale older error landing last is dropped too (#114 QA Low)", async () => {
  const { sandbox, pending } = rig();
  const first = sandbox.__refresh();
  const second = sandbox.__refresh();
  pending[1].resolve([{ gameId: 2 }]);
  await second;
  pending[0].reject(new Error("old failure"));
  await first;
  assert.deepEqual(sandbox.__jobs(), [{ gameId: 2 }]);
  assert.equal(sandbox.downloadsErrorEl.hidden, true, "error stays cleared by the newer success");
  assert.equal(sandbox.renders, 1);
});

test("a single refresh still applies state and surfaces errors", async () => {
  const { sandbox, pending } = rig();
  const ok = sandbox.__refresh();
  pending[0].resolve([{ gameId: 7 }]);
  await ok;
  assert.deepEqual(sandbox.__jobs(), [{ gameId: 7 }]);
  assert.equal(sandbox.downloadsErrorEl.hidden, true);
  assert.equal(sandbox.renders, 1);

  const bad = sandbox.__refresh();
  pending[1].reject(new Error("boom"));
  await bad;
  assert.equal(sandbox.downloadsErrorEl.hidden, false, "current failure is shown");
  assert.match(sandbox.downloadsErrorEl.textContent, /boom/);
  assert.equal(sandbox.renders, 2, "current failure still renders");
});
