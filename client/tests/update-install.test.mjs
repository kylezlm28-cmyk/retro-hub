// Update install confirm guards (issue #35 slice 2).
// Run: node --test client/tests/update-install.test.mjs
// Extracts the shipped install-confirm functions from app.js and
// runs them against stubs: Later holds the first focus, nothing
// invokes install_update while a game runs or a download is
// active, and the happy path passes the exact verified file.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { createRequire } from "node:module";
import vm from "node:vm";

const require = createRequire(import.meta.url);
const RetroNav = require("../src/nav.js");
const I18n = require("../src/i18n.js");
I18n.setLang("en");
const here = dirname(fileURLToPath(import.meta.url));
const js = readFileSync(join(here, "..", "src", "app.js"), "utf8");

const start = js.indexOf("function installBlockedReason()");
const end = js.indexOf("updateInstallBtn.addEventListener", start);
assert.ok(start >= 0 && end > start, "install confirm functions found in app.js");
const fnText = js.slice(start, end);

function rig() {
  const sandbox = {
    RetroNav,
    t: (key, vars) => I18n.t(key, vars),
    playUiSound() {},
    pendingBack: false,
    playing: false,
    job: null,
    updateDownloadInFlight: false,
    downloadsJobs: [],
    freshJobs: [],
    updateCandidate: { tag: "v0.2.0" },
    downloadedUpdate: {
      tag: "v0.2.0", version: "0.2.0",
      path: "C:\\Temp\\retro-hub-update\\v0.2.0\\Retro.Hub_0.2.0_x64-setup.exe",
      sha256: "abc123",
    },
    calls: [],
    feedback: [],
    focused: null,
  };
  const el = (name) => ({
    hidden: name === "dialog",
    textContent: "",
    focus() { sandbox.focused = name; },
  });
  sandbox.installConfirmEl = el("dialog");
  sandbox.installConfirmEl.hidden = true;
  sandbox.installConfirmSubEl = el("sub");
  sandbox.installLaterBtn = el("later");
  sandbox.installNowBtn = el("installNow");
  sandbox.updateInstallBtn = el("updateInstallBtn");
  sandbox.updateDetailEl = el("detail");
  sandbox.updateDetailEl.hidden = true;
  sandbox.menuFeedback = (text, isErr) => sandbox.feedback.push({ text, isErr: !!isErr });
  sandbox.invoke = async (cmd, args) => {
    sandbox.calls.push({ cmd, args, dialogHidden: sandbox.installConfirmEl.hidden });
    if (cmd === "list_downloads") return sandbox.freshJobs;
    if (cmd === "install_update") return null;
    throw new Error("unexpected command " + cmd);
  };
  vm.createContext(sandbox);
  vm.runInContext(
    "let installConfirmOpen = false;\nlet installConfirmBusy = false;\n" +
    fnText +
    "\nthis.__open = openInstallConfirm; this.__close = closeInstallConfirm;" +
      " this.__confirm = confirmInstallUpdate; this.__blocked = installBlockedReason;" +
      " this.__isOpen = () => installConfirmOpen;",
    sandbox,
  );
  return sandbox;
}

test("opening the confirm focuses Later and names the version (#35 slice 2)", () => {
  const s = rig();
  s.__open();
  assert.equal(s.__isOpen(), true);
  assert.equal(s.installConfirmEl.hidden, false);
  assert.equal(s.focused, "later", "Later holds the first focus, never Install now");
  assert.match(s.installConfirmSubEl.textContent, /0\.2\.0/);
  s.__close();
  assert.equal(s.__isOpen(), false);
  assert.equal(s.installConfirmEl.hidden, true);
  assert.equal(s.focused, "updateInstallBtn", "closing returns focus to Install now");
  assert.equal(s.calls.length, 0, "closing installs nothing");
});

test("blocked while a game runs: the dialog never opens (#35 slice 2)", () => {
  const s = rig();
  s.playing = true;
  s.__open();
  assert.equal(s.__isOpen(), false);
  assert.match(s.feedback.at(-1).text, /Close the game/);
  s.playing = false;
  s.job = { id: 1 };
  s.__open();
  assert.equal(s.__isOpen(), false, "a running job also blocks");
});

test("blocked for a stale download whose tag is not on screen (#35 slice 2)", () => {
  const s = rig();
  s.downloadedUpdate = { ...s.downloadedUpdate, tag: "v0.1.0" };
  assert.match(s.__blocked(), /no longer the version/);
  s.__open();
  assert.equal(s.__isOpen(), false);
  assert.equal(s.calls.length, 0);
});

test("confirm re-checks a fresh job list and refuses a live download", async () => {
  const s = rig();
  s.__open();
  assert.equal(s.__isOpen(), true);
  s.freshJobs = [{ gameId: 9, state: "downloading" }];
  await s.__confirm();
  assert.equal(s.__isOpen(), false, "dialog closes on refusal, back to the pane");
  assert.match(s.updateDetailEl.textContent, /Could not install/);
  assert.ok(!s.calls.some((c) => c.cmd === "install_update"), "installer never invoked");
});

test("happy path invokes install_update once with the exact verified file", async () => {
  const s = rig();
  s.__open();
  await s.__confirm();
  const installs = s.calls.filter((c) => c.cmd === "install_update");
  assert.equal(installs.length, 1);
  assert.equal(installs[0].args.path, s.downloadedUpdate.path);
  assert.equal(installs[0].args.sha256, "abc123");
  assert.equal(installs[0].dialogHidden, true, "dialog is closed before the invoke");
  assert.match(s.updateDetailEl.textContent, /Installing/);
});
