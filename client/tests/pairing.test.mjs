// First-access pairing flow (issue #158): post-pair library refresh,
// paired Settings visibility, re-pair confirmation and load-error
// actions. Extracts the shipped functions from app.js and runs them
// against small stubs, plus static checks on the shipped page/Rust.
// Run: node --test client/tests/pairing.test.mjs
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
const src = join(here, "..", "src");
const html = readFileSync(join(src, "index.html"), "utf8");
const js = readFileSync(join(src, "app.js"), "utf8");
const rustMain = readFileSync(join(here, "..", "src-tauri", "src", "main.rs"), "utf8");

function slice(startMarker, endMarker) {
  const start = js.indexOf(startMarker);
  const end = js.indexOf(endMarker, start + startMarker.length);
  assert.ok(start >= 0 && end > start, `found ${startMarker} .. ${endMarker}`);
  return js.slice(start, end);
}

test("first-access pairing form is the unpaired screen with real fields, steps and error area (#158)", () => {
  const start = html.indexOf('id="screen-pairing"');
  const end = html.indexOf('id="screen-settings"');
  assert.ok(start >= 0 && end > start, "pairing screen exists before Settings");
  const screen = html.slice(start, end);
  assert.ok(screen.includes('id="pairing-form"'), "pairing form");
  assert.ok(screen.includes('id="pairing-url"'), "server address input");
  assert.ok(screen.includes('id="pairing-code"'), "pairing code input");
  assert.ok(screen.includes('id="pairing-submit"'), "pair submit button");
  assert.ok(screen.includes('id="pairing-steps"'), "numbered step hints");
  assert.ok(screen.includes('id="pairing-error"'), "visible error region");
  assert.ok(screen.includes('id="pairing-error-action"'), "error action (e.g. advanced sign-in on 503)");
  assert.ok(screen.includes('id="pairing-mode-toggle"'), "advanced sign-in toggle");
  assert.ok(screen.includes('id="pairing-manual"'), "manual sign-in input exists only here");
  assert.ok(screen.includes('id="pairing-legend"'), "pairing legend");
  assert.ok(html.indexOf('src="i18n.js"') > 0 && html.indexOf('src="i18n.js"') < html.indexOf('src="app.js"'), "i18n.js loads before app.js");
  assert.ok(!html.includes('id="notice-steps"'), "old pairing notice steps removed");
});

test("showNotPaired opens the pairing screen with Not paired, never Connecting (#158)", () => {
  assert.ok(js.includes("function showNotPaired()"), "showNotPaired exists");
  const fn = slice("function showNotPaired() {", "// Empty-library flag");
  assert.ok(fn.includes('setServerState("notPaired")'), "status is Not paired before any request");
  assert.ok(fn.includes('openPairing("first")'), "first access opens the pairing screen");
  assert.ok(!fn.includes("showNotice"), "no generic notice / Open Settings detour");
  assert.ok(js.includes('setServerState("pairing")'), "status changes only while a pairing request is running");
  assert.ok(js.includes('pairing: ["server.pairing", "server.pairing"]'), "pairing status label");
  assert.ok(js.includes('notPaired: ["server.notPaired", "server.notPaired"]'), "Not paired label comes from i18n");
});

test("pair success awaits refreshGames immediately and lands in the library (#158)", async () => {
  const sandbox = {
    RetroNav,
    pairingView: "first",
    paired: false,
    panelFrom: "systems",
    field: () => ({ value: "" }),
    renderMenuConfig: (cfg) => { sandbox.renders.push(cfg); },
    renders: [],
    pairingCodeInput: { value: "4821-7730" },
    pairingManualInput: { value: "manual-secret" },
    busyCalls: [],
    setPairingBusy: (on) => { sandbox.busyCalls.push(on); },
    clearCalls: 0,
    clearPairingError: () => { sandbox.clearCalls += 1; },
    closeQuickProfile: () => {},
    applied: [],
    applyScreen: (name) => { sandbox.applied.push(name); },
    refreshCalls: 0,
    refreshResolve: null,
    refreshGames: () => {
      sandbox.refreshCalls += 1;
      return new Promise((resolve) => { sandbox.refreshResolve = resolve; });
    },
    animations: [],
    enterAnimation: (name) => { sandbox.animations.push(name); },
    pickerCalls: 0,
    maybeShowUserPickerAtStartup: () => { sandbox.pickerCalls += 1; },
    window: {},
  };
  vm.createContext(sandbox);
  const fn = slice("async function finishPairing(config) {", "async function submitPairing(event) {");
  vm.runInContext(fn + "\nthis.__finish = finishPairing;", sandbox);
  const done = sandbox.__finish({
    hasToken: true,
    serverUrl: "http://192.168.2.4:8080",
    xeniaPath: "",
    cacheLimitMb: 20480,
    cacheDir: "/cache",
  });
  assert.equal(sandbox.paired, true, "paired flips before refresh");
  assert.equal(sandbox.applied[0], "systems", "pairing screen closes onto the home screen");
  assert.equal(sandbox.refreshCalls, 1, "library load starts immediately after pairing");
  assert.equal(sandbox.renders.length, 1, "config is rendered into Settings");
  assert.equal(sandbox.pairingCodeInput.value, "", "pairing code cleared");
  assert.equal(sandbox.pairingManualInput.value, "", "manual value cleared");
  assert.equal(sandbox.busyCalls.at(-1), false, "busy state cleared");
  assert.equal(sandbox.animations.length, 0, "entrance waits for the library result");
  sandbox.refreshResolve(true);
  await done;
  assert.deepEqual(sandbox.animations, ["systems"], "library opens once games loaded");
  assert.equal(sandbox.pickerCalls, 1, "first-run picker runs after landing");
});

test("pair success whose library load fails still leaves the pairing screen for the error screen (#158)", async () => {
  const sandbox = {
    RetroNav,
    pairingView: "first",
    paired: false,
    panelFrom: "systems",
    field: () => ({ value: "" }),
    renderMenuConfig: () => {},
    pairingCodeInput: { value: "" },
    pairingManualInput: { value: "" },
    setPairingBusy: () => {},
    clearPairingError: () => {},
    closeQuickProfile: () => {},
    applied: [],
    applyScreen: (name) => { sandbox.applied.push(name); },
    refreshCalls: 0,
    refreshGames: async () => { sandbox.refreshCalls += 1; return false; },
    animations: [],
    enterAnimation: () => { sandbox.animations.push(1); },
    maybeShowUserPickerAtStartup: () => {},
    window: {},
  };
  vm.createContext(sandbox);
  vm.runInContext(
    slice("async function finishPairing(config) {", "async function submitPairing(event) {") + "\nthis.__finish = finishPairing;",
    sandbox,
  );
  await sandbox.__finish({ hasToken: true, serverUrl: "http://s", cacheDir: "/c" });
  assert.equal(sandbox.refreshCalls, 1);
  assert.deepEqual(sandbox.applied, ["systems"], "pairing screen closed even when load fails");
  assert.equal(sandbox.animations.length, 0, "no home entrance over the error notice");
  assert.ok(js.includes('if (!config || !config.hasToken) throw new Error("server answered pairing without a sign-in value");'), "no silent success without a pairing result");
  assert.ok(js.includes("await finishPairing(config);"), "submit waits for finishPairing (and its refreshGames)");
});

test("Settings > Server visibility when paired: read-only server + Advanced Re-pair, no pairing fields (#158)", () => {
  function rig() {
    const id = (name) => ({
      name,
      hidden: false,
      textContent: "",
      title: "",
      dataset: {},
      attrs: {},
      setAttribute(key, value) { this.attrs[key] = value; },
    });
    const elements = {};
    for (const name of ["pair-state", "server-paired-rows", "server-unpaired-rows", "server-advanced", "advanced-toggle", "advanced-server", "cache-dir"]) {
      elements[name] = id(name);
    }
    const sandbox = {
      t: (key) => key,
      field: (name) => elements[name],
      syncRows: () => {},
      syncSaveBar: () => {},
      sandbox: null,
    };
    vm.createContext(sandbox);
    vm.runInContext(slice("function renderMenuConfig(config) {", "function menuFeedback(") + "\nthis.__render = renderMenuConfig;", sandbox);
    return { sandbox, elements };
  }
  const paired = rig();
  paired.sandbox.__render({ hasToken: true, serverUrl: "http://192.168.2.4:8080", cacheDir: "/cache" });
  assert.equal(paired.elements["pair-state"].textContent, "settings.paired");
  assert.equal(paired.elements["pair-state"].dataset.good, "true");
  assert.equal(paired.elements["server-paired-rows"].hidden, false, "paired server address visible");
  assert.equal(paired.elements["server-unpaired-rows"].hidden, true, "unpaired pairing pointer hidden");
  assert.equal(paired.elements["server-advanced"].hidden, false, "Advanced fold available");
  const unpaired = rig();
  unpaired.sandbox.__render({ hasToken: false, serverUrl: "http://192.168.2.4:8080", cacheDir: "/cache" });
  assert.equal(unpaired.elements["pair-state"].textContent, "settings.notPaired");
  assert.equal(unpaired.elements["server-paired-rows"].hidden, true);
  assert.equal(unpaired.elements["server-unpaired-rows"].hidden, false, "unpaired pane points at the pairing screen");
  assert.equal(unpaired.elements["server-advanced"].hidden, true, "Re-pair hidden when not paired");
  assert.equal(unpaired.elements["advanced-server"].hidden, true, "fold starts closed");
  assert.equal(unpaired.elements["advanced-toggle"].attrs["aria-expanded"], "false");
  // The visible paired server is the read-only row, and the pair form
  // lives only on #screen-pairing.
  const pane = html.slice(html.indexOf('data-pane="server"'), html.indexOf('data-pane="storage"'));
  assert.ok(pane.includes('id="server-paired-url"'), "paired address shown");
  assert.ok(!pane.includes('id="pair"'), "no pair button in Settings");
  assert.ok(!pane.includes('data-edit="pair-code"'), "no pairing code row in Settings");
});

test("Server Advanced actions: Re-pair keeps the token, Disconnect calls unpair_server (#158)", async () => {
  function rig() {
    const sandbox = {
      rePairConfirmOpen: true,
      serverAction: "repair",
      serverActionBusy: false,
      rePairConfirmBtn: { setAttribute() {} },
      rePairConfirmEl: { dataset: {} },
      paintServerConfirm: () => {},
      playUiSound: () => {},
      closeCalls: 0,
      closeRePairConfirm: () => {
        sandbox.closeCalls += 1;
        sandbox.rePairConfirmOpen = false;
      },
      opened: [],
      openPairing: (view) => { sandbox.opened.push(view); },
      paired: true,
      pairingUrlInput: { value: "http://old" },
      rendered: [],
      renderMenuConfig: (cfg) => { sandbox.rendered.push(cfg); },
      states: [],
      setServerState: (state) => { sandbox.states.push(state); },
      invokeCalls: [],
      reject: false,
      invoke: async (cmd) => {
        sandbox.invokeCalls.push(cmd);
        if (sandbox.reject) throw new Error("unpair failed");
        return { hasToken: false, serverUrl: "http://192.168.2.4:8080", cacheDir: "/c" };
      },
      feedback: [],
      menuFeedback: (msg, error) => { sandbox.feedback.push([msg, !!error]); },
    };
    vm.createContext(sandbox);
    vm.runInContext(
      slice("async function confirmServerAction() {", "// Applies the current language") + "\nthis.__confirm = confirmServerAction;",
      sandbox,
    );
    return sandbox;
  }
  // Re-pair: opens the pairing screen in repair mode and keeps the
  // current pairing until a new code succeeds.
  const repair = rig();
  await repair.__confirm();
  assert.deepEqual(repair.invokeCalls, [], "Re-pair does not call unpair_server");
  assert.deepEqual(repair.opened, ["repair"], "opens the repair pairing screen");
  assert.equal(repair.closeCalls, 1);
  assert.equal(repair.paired, true, "old pairing kept until the new code succeeds");
  // Disconnect: clears the pairing via Rust, resets Settings and opens
  // first-access pairing with the saved server URL prefilled.
  const disconnect = rig();
  disconnect.serverAction = "disconnect";
  await disconnect.__confirm();
  assert.deepEqual(disconnect.invokeCalls, ["unpair_server"], "confirmation disconnects via Rust");
  assert.equal(disconnect.paired, false);
  assert.equal(disconnect.rendered.length, 1, "Settings reflects the unpaired state");
  assert.deepEqual(disconnect.states, ["notPaired"]);
  assert.equal(disconnect.pairingUrlInput.value, "http://192.168.2.4:8080", "saved server URL prefilled");
  assert.deepEqual(disconnect.opened, ["first"], "opens first-access pairing after disconnect");
  assert.equal(disconnect.closeCalls, 1);
  assert.equal(disconnect.serverActionBusy, false);
  // Failed disconnect keeps the pairing and reports the error.
  const failed = rig();
  failed.serverAction = "disconnect";
  failed.reject = true;
  await failed.__confirm();
  assert.deepEqual(failed.invokeCalls, ["unpair_server"]);
  assert.equal(failed.paired, true, "failed disconnect keeps the current pairing");
  assert.deepEqual(failed.opened, [], "pairing screen not opened after a failed disconnect");
  assert.match(failed.feedback.at(-1)[0], /unpair failed|Could not disconnect/);
  assert.equal(failed.feedback.at(-1)[1], true);
  assert.equal(failed.serverActionBusy, false);
  assert.equal(failed.closeCalls, 1);
  // Settings carries both secondary actions under Advanced.
  const pane = html.slice(html.indexOf('data-pane="server"'), html.indexOf('data-pane="storage"'));
  assert.ok(html.includes('id="re-pair-confirm-dialog"'), "confirmation dialog exists");
  assert.ok(pane.includes('id="re-pair"'), "Re-pair row exists in Advanced");
  assert.ok(pane.includes('id="disconnect"'), "Disconnect row exists in Advanced");
  assert.ok(html.indexOf('id="re-pair"') > html.indexOf('id="advanced-server"'), "Re-pair inside the collapsed Advanced fold");
  assert.ok(html.indexOf('id="disconnect"') > html.indexOf('id="advanced-server"'), "Disconnect inside the collapsed Advanced fold");
  assert.ok(rustMain.includes("async fn unpair_server"), "Rust unpair command exists");
  assert.ok(rustMain.includes("unpair_server,"), "unpair_server is registered in generate_handler");
});

test("final pairing polish: 503 action focus, pt-BR breaks, localized OSK, Advanced chevron (#158)", () => {
  const i18n = readFileSync(join(src, "i18n.js"), "utf8");
  const css = readFileSync(join(src, "style.css"), "utf8");
  // 503 unavailable: single localized action ("Use advanced sign-in" /
  // "Usar acesso avançado"), focus moves to it, bottom toggle hides.
  assert.ok(js.includes('showPairingError("pairing.error.unavailable", { actionKey: "pairing.error.use_manual", actionKind: "manual" });'), "503 action uses the dedicated label");
  assert.ok(js.includes("pairingErrorAction.focus();"), "503 focus moves to the error action");
  assert.ok(js.includes("pairingModeToggleEl.hidden = !!pairingErrorActionKey;"), "bottom toggle hidden while an error action shows");
  assert.ok(i18n.includes('"pairing.error.use_manual": "Use advanced sign-in"'));
  assert.ok(i18n.includes('"pairing.error.use_manual": "Usar acesso avançado"'));
  // pt-BR title no widow + non-breaking hyphen in the code example.
  assert.ok(i18n.includes('"pairing.title": "Conecte-se ao\\nseu servidor"'), "pt-BR title break");
  assert.ok(i18n.includes("4821\u20117730") || i18n.includes("4821‑7730"), "non-breaking hyphen in code example");
  assert.ok(css.includes("white-space: pre-line"), "pairing title respects the line break");
  // Localized OSK action keys and legend.
  for (const key of ["osk.delete", "osk.clear", "osk.done", "osk.shift", "osk.space", "osk.cancel", "osk.insertSpace", "osk.doneKbd"]) {
    assert.ok(i18n.includes(`"${key}":`), `${key} exists`);
  }
  assert.ok(i18n.includes('"osk.delete": "Apagar"') && i18n.includes('"osk.done": "Pronto"'), "pt-BR OSK keys");
  assert.ok(js.includes('key.kind === "back" ? "osk.delete" : "osk." + key.kind'), "OSK renders localized action keys");
  assert.ok(html.includes('data-i18n="osk.delete"') && html.includes('data-i18n="osk.done"'), "OSK legend localized in markup");
  // Advanced toggle afforance: chevron flips on aria-expanded.
  assert.ok(css.includes("#advanced-toggle::after"), "Advanced chevron exists");
  assert.ok(css.includes('#advanced-toggle[aria-expanded="true"]::after'), "chevron flips when expanded");
});

test("showLoadError names the cause and wires Retry + Open Settings for every paired failure kind (#158)", () => {
  function rig() {
    const sandbox = {
      RetroNav,
      showNotPairedCalls: 0,
      showNotPaired: () => { sandbox.showNotPairedCalls += 1; },
      retryCalls: 0,
      retryStartupLoad: () => { sandbox.retryCalls += 1; },
      refreshCalls: 0,
      refreshGames: () => { sandbox.refreshCalls += 1; },
      settingsCalls: 0,
      openSettings: () => { sandbox.settingsCalls += 1; },
      notices: [],
      showNotice: (...args) => { sandbox.notices.push(args); },
    };
    vm.createContext(sandbox);
    vm.runInContext(slice("function showLoadError(e) {", "// Retry after a config read failure") + "\nthis.__show = showLoadError;", sandbox);
    return sandbox;
  }
  const s = rig();
  s.__show({ kind: "unreachable", message: "Cannot reach the server at http://192.168.2.4:8080. Is retro-hub-server running?" });
  let [title, text, label, action, icon, secondLabel, secondAction] = s.notices.at(-1);
  assert.equal(title, "Cannot reach the server");
  assert.match(text, /^Tried http:\/\/192\.168\.2\.4:8080/);
  assert.equal(label, "Retry");
  assert.equal(secondLabel, "Open Settings");
  assert.equal(icon, "unreachable");
  action();
  assert.equal(s.refreshCalls, 1, "Retry reloads the library");
  secondAction();
  assert.equal(s.settingsCalls, 1, "Open Settings opens Settings");

  s.__show({ kind: "unauthorized", message: "Could not load the library: Pairing expired or invalid (401)." });
  [title, text, label, action, icon, secondLabel, secondAction] = s.notices.at(-1);
  assert.equal(title, "Pairing expired or invalid");
  assert.match(text, /Re-pair this PC/);
  assert.equal(label, "Open Settings", "unauthorized prefers Settings");
  assert.equal(secondLabel, "Retry");
  action();
  assert.equal(s.settingsCalls, 2);
  secondAction();
  assert.equal(s.refreshCalls, 2);

  s.__show({ kind: "server_error", message: "Could not load the library: server answered 500." });
  [title, text, label, , icon] = s.notices.at(-1);
  assert.equal(title, "Server error");
  assert.match(text, /500/);
  assert.equal(label, "Retry");
  assert.equal(icon, "server_error");

  s.__show({ kind: "bad_response", message: "cannot read game list: expected value" });
  [title, text] = s.notices.at(-1);
  assert.equal(title, "Unexpected response from the server");
  assert.match(text, /expected value/);

  s.__show({ kind: "config_error", message: "cannot find config folder" });
  [title, text, label, action] = s.notices.at(-1);
  assert.equal(title, "Could not read settings");
  assert.match(text, /cannot find config folder/);
  assert.equal(label, "Retry");
  action();
  assert.equal(s.retryCalls, 1, "config Retry reloads settings, not list_games");

  s.__show({ kind: "token_missing", message: "Not paired yet" });
  assert.equal(s.showNotPairedCalls, 1, "token_missing returns to the pairing screen");
  assert.ok(js.includes('showLoadError({ kind: "config_error", message: String(e) });'), "loadConfig failure uses the config error screen");
  assert.ok(js.includes("function retryStartupLoad()"), "config Retry has a startup reload path");
});
