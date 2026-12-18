// UI/UX audit batch 2 (issues #174, #175, #178).
// Run: node --test client/tests/ui-audit-batch2.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { createRequire } from "node:module";
import vm from "node:vm";

const require = createRequire(import.meta.url);
const here = dirname(fileURLToPath(import.meta.url));
const src = join(here, "..", "src");
const I18n = require("../src/i18n.js");
const RetroNav = require("../src/nav.js");
const html = readFileSync(join(src, "index.html"), "utf8");
const js = readFileSync(join(src, "app.js"), "utf8");
const css = readFileSync(join(src, "style.css"), "utf8");
const tauri = join(here, "..", "src-tauri", "src");
const mainRs = readFileSync(join(tauri, "main.rs"), "utf8");
const savesRs = readFileSync(join(tauri, "saves.rs"), "utf8");
const libraryRs = readFileSync(join(tauri, "library.rs"), "utf8");
const configRs = readFileSync(join(tauri, "config.rs"), "utf8");

function sliceFn(name, endMarker) {
  const start = js.indexOf(name);
  assert.ok(start >= 0, `${name} found in app.js`);
  const end = js.indexOf(endMarker, start);
  assert.ok(end > start, `${endMarker} found after ${name}`);
  return js.slice(start, end);
}

function elStub() {
  return {
    hidden: false,
    textContent: "",
    disabled: false,
    value: 0,
    dataset: {},
    children: [],
    appendChild(child) { this.children.push(child); },
    replaceChildren(...children) { this.children = children; },
    querySelector() { return null; },
    setAttribute() {},
    addEventListener() {},
    focus() {},
  };
}

test("#174 Saves loads server versions for server-only games and shows empty/error states", async () => {
  const fnText = sliceFn("function ensureVersionsLoaded(game) {", "\nfunction saveVersionWhen");
  const rig = () => {
    const s = {
      saveVersions: {},
      saveVersionsError: {},
      versionsLoading: new Set(),
      optionsOpen: false,
      optionsGame: null,
      optionsView: "saves",
      restoreConfirmOpen: false,
      calls: [],
      reject: false,
      list: [{ machineId: "pc-b", version: 1, playedUnix: 100, isThisPc: false, files: [] }],
      rendered: [],
      renderVersions(game) { s.rendered.push(game.id); },
      invoke: async (cmd, args) => {
        s.calls.push([cmd, args]);
        if (s.reject) throw new Error("server offline");
        return s.list;
      },
    };
    vm.createContext(s);
    vm.runInContext(fnText + "\nthis.__load = ensureVersionsLoaded;", s);
    return s;
  };
  const ok = rig();
  const game = { id: 7, title: "Castlevania - Aria of Sorrow", cached: false };
  const versions = await ok.__load(game);
  assert.equal(ok.calls.length, 1, "server-only game still fetches versions");
  assert.equal(ok.calls[0][0], "list_save_versions");
  assert.equal(ok.calls[0][1].gameId, 7, "fetches versions for the selected game");
  assert.equal(versions.length, 1, "server versions returned");
  assert.equal(ok.saveVersions[7].length, 1);
  assert.equal(ok.saveVersionsError[7], undefined);
  assert.equal(ok.versionsLoading.has(7), false, "loading flag cleared");

  const bad = rig();
  bad.optionsOpen = true;
  bad.optionsGame = { id: 9 };
  bad.reject = true;
  const failed = await bad.__load({ id: 9, cached: false });
  assert.equal(failed, null);
  assert.match(bad.saveVersionsError[9], /server offline/, "failure stays an error, not empty history");
  assert.deepEqual(bad.rendered, [9], "open Saves view repaints the error state");
  assert.equal(bad.saveVersions[9], undefined);

  // renderVersions: empty state, error state, disabled restore + note for
  // a server-only game.
  const rvText = sliceFn("function renderVersions(game) {", "\n// Restore confirmation");
  const renderRig = () => {
    const s = {
      saveVersions: {},
      saveVersionsError: {},
      startedId: null,
      saveVersionWhen: () => "Yesterday",
      saveVersionPc: () => "Another PC",
      saveVersionSize: () => "16 KB",
      t: (key, vars) => I18n.t(key, vars),
      optionsView: "saves",
      restoreConfirmOpen: false,
      optionsGame: null,
      savesVersionsListEl: elStub(),
      savesVersionsEmptyEl: elStub(),
      savesVersionsErrorEl: elStub(),
      savesVersionsNoteEl: elStub(),
      savesVersionsTitleEl: elStub(),
      document: { activeElement: {}, body: {}, createElement: () => elStub() },
      openRestoreConfirm() {},
    };
    s.document.activeElement = s.document.body;
    vm.createContext(s);
    vm.runInContext(rvText + "\nthis.__render = renderVersions;", s);
    return s;
  };
  const versionsFor = (s, game, versions, error) => {
    if (versions !== undefined) s.saveVersions[game.id] = versions;
    if (error !== undefined) s.saveVersionsError[game.id] = error;
    s.optionsGame = game;
    s.__render(game);
  };
  const list = [{ machineId: "pc-b", version: 1, playedUnix: 100, isThisPc: false, files: [] }];
  const serverOnly = renderRig();
  versionsFor(serverOnly, { id: 7, cached: false }, list, undefined);
  assert.equal(serverOnly.savesVersionsEmptyEl.hidden, true, "non-empty versions hide empty state");
  assert.equal(serverOnly.savesVersionsErrorEl.hidden, true);
  assert.equal(serverOnly.savesVersionsNoteEl.hidden, false, "server-only note explains disabled restore");
  assert.equal(serverOnly.savesVersionsListEl.children.length, 1);
  assert.equal(serverOnly.savesVersionsListEl.children[0].disabled, true, "restore disabled without local copy");

  const cached = renderRig();
  versionsFor(cached, { id: 8, cached: true }, list, undefined);
  assert.equal(cached.savesVersionsNoteEl.hidden, true, "no note for a cached game");
  assert.equal(cached.savesVersionsListEl.children[0].disabled, false, "restore enabled on device");

  const empty = renderRig();
  versionsFor(empty, { id: 9, cached: false }, [], undefined);
  assert.equal(empty.savesVersionsEmptyEl.hidden, false, "empty server state is shown");
  assert.equal(empty.savesVersionsNoteEl.hidden, true);
  assert.equal(empty.savesVersionsErrorEl.hidden, true);
  assert.equal(
    I18n.t("saves.versionsEmpty"),
    "No saved versions on the server yet.",
  );

  const errored = renderRig();
  versionsFor(errored, { id: 10, cached: false }, undefined, "boom");
  assert.equal(errored.savesVersionsErrorEl.hidden, false, "error line is shown");
  assert.match(errored.savesVersionsErrorEl.textContent, /boom/);
  assert.equal(errored.savesVersionsEmptyEl.hidden, true, "error is not misreported as empty");
  assert.equal(errored.savesVersionsNoteEl.hidden, true);

  // Local section copy and subtitle for a server-only game (#174).
  const slText = sliceFn("function renderSavesList(game) {", "\nfunction renderInfoView");
  const localRig = () => {
    const s = {
      saveLists: {},
      startedId: null,
      RetroNav,
      t: (key, vars) => I18n.t(key, vars),
      formatSize: (n) => `${n} B`,
      saveDateText: () => "Yesterday",
      savesSubEl: elStub(),
      savesListEl: elStub(),
      savesEmptyEl: elStub(),
      document: { createElement: () => elStub() },
    };
    vm.createContext(s);
    vm.runInContext(slText + "\nthis.__render = renderSavesList;", s);
    return s;
  };
  I18n.setLang("en");
  const remoteGame = { id: 7, title: "Castlevania", cached: false };
  const localRemote = localRig();
  localRemote.saveLists[7] = [];
  localRemote.__render(remoteGame);
  assert.equal(
    localRemote.savesSubEl.textContent,
    "Castlevania · Not on this device",
    "server-only subtitle does not claim 0 local saves",
  );
  assert.equal(localRemote.savesEmptyEl.textContent, "This game is not on this device yet.");
  assert.equal(localRemote.savesEmptyEl.hidden, false);

  I18n.setLang("pt-BR");
  const localCached = localRig();
  localCached.saveLists[8] = [];
  localCached.__render({ id: 8, title: "Castlevania", cached: true });
  assert.equal(localCached.savesSubEl.textContent, "Castlevania · 0 saves");
  assert.equal(localCached.savesEmptyEl.textContent, "Nenhum save encontrado neste aparelho.");
  assert.ok(js.includes('if (!(optionsGame.cached === true || optionsGame.id === startedId)) return;'), "restore confirm also guarded for server-only games");
  assert.ok(js.includes("if (optionsView === \"saves\" && !restoreConfirmOpen) renderVersions(optionsGame);"), "open Saves view repaints versions on language switch");
  I18n.setLang("en");
});

test("#175 launch view shows progress/percent, Cancel, and keeps Downloads reachable", async () => {
  const block = sliceFn("function renderLaunchLegend() {", "\nasync function play(gameId, title) {");
  const rig = () => {
    const s = {
      RetroNav,
      t: (key, vars) => I18n.t(key, vars),
      launchViewEl: elStub(),
      launchFailEl: elStub(),
      launchFailTextEl: elStub(),
      launchFailDetailEl: elStub(),
      launchRetryBtn: elStub(),
      launchBackBtn: elStub(),
      launchStepsEl: elStub(),
      launchDetailEl: elStub(),
      launchProgressRowEl: elStub(),
      launchProgressEl: elStub(),
      launchProgressPctEl: elStub(),
      launchCancelBtn: elStub(),
      launchLegendEl: elStub(),
      launchLegendRetryEl: elStub(),
      launchLegendBackEl: elStub(),
      launchLegendDownloadsEl: elStub(),
      launchLegendCancelEl: elStub(),
      launchGame: null,
      launchFailureOpen: false,
      launchCancelBusy: false,
      job: null,
      fillLaunchGame() {},
      renderPlayState() {},
      playUiSound() {},
      calls: [],
      focus: null,
      invoke: async (cmd, args) => { s.calls.push([cmd, args]); return { state: "cancelled" }; },
      document: { activeElement: {}, body: {} },
    };
    s.document.activeElement = s.document.body;
    s.launchViewEl.hidden = true;
    s.launchStepsEl.querySelectorAll = () => [];
    s.launchRetryBtn.focus = () => { s.focus = "retry"; };
    s.launchCancelBtn.focus = () => { s.focus = "cancel"; };
    s.launchCancelBtn.addEventListener = () => {};
    vm.createContext(s);
    vm.runInContext(
      block +
      "\nthis.__show = showLaunchView; this.__hide = hideLaunchView;" +
      " this.__fail = showLaunchFailure; this.__step = renderLaunchSteps;" +
      " this.__job = setJob; this.__cancel = cancelLaunchDownload;",
      s,
    );
    return s;
  };

  const s = rig();
  const game = { id: 5, title: "Halo 3", system_id: "xbox360" };
  s.job = {
    id: 5, title: "Halo 3", pct: 0, text: "Getting ready",
    seenChecking: false, hasProgress: false, cancellable: false,
  };
  s.__show(game);
  assert.equal(s.launchViewEl.hidden, false);
  assert.equal(s.launchProgressRowEl.hidden, true, "progress hidden before bytes arrive");
  assert.equal(s.launchProgressPctEl.textContent, "");
  assert.equal(s.launchCancelBtn.hidden, true, "cancel hidden until a cancellable game download runs");
  assert.equal(s.launchLegendEl.hidden, false, "running legend is shown (Y Downloads)");
  assert.equal(s.launchLegendRetryEl.hidden, true);
  assert.equal(s.launchLegendBackEl.hidden, true);
  assert.equal(s.launchLegendDownloadsEl.hidden, false);
  assert.equal(s.launchLegendCancelEl.hidden, true);

  s.__job(42, "Downloading, 1 GB of 2 GB", { cancellable: true });
  assert.equal(s.job.hasProgress, true);
  assert.equal(s.job.cancellable, true);
  assert.equal(s.launchProgressRowEl.hidden, false);
  assert.equal(s.launchProgressEl.value, 42, "real progress value reaches the bar");
  assert.equal(s.launchProgressPctEl.textContent, "42%", "percent is shown");
  assert.equal(s.launchCancelBtn.hidden, false);
  assert.equal(s.launchCancelBtn.disabled, false);
  assert.equal(s.launchLegendCancelEl.hidden, false, "Esc/B Cancel legend appears");

  s.__job(100, "Checking the files", { cancellable: true });
  assert.equal(s.job.cancellable, false, "no cancel once the download is complete and verifying");
  assert.equal(s.launchCancelBtn.hidden, true);
  assert.equal(s.launchProgressEl.value, 100);
  assert.equal(s.launchProgressPctEl.textContent, "100%");

  s.__job(55, "Downloading, 1.1 GB of 2 GB", { cancellable: true });
  await s.__cancel();
  assert.equal(s.calls.length, 1, "Cancel calls one backend command");
  assert.equal(s.calls[0][0], "cancel_download");
  assert.equal(s.calls[0][1].gameId, 5, "Cancel targets the launching game");
  assert.equal(s.launchViewEl.hidden, true, "Cancel returns to the library");
  assert.equal(s.launchCancelBtn.hidden, true);
  assert.equal(s.launchLegendEl.hidden, true);

  const f = rig();
  f.job = { id: 6, title: "Boom", pct: 0, text: "", hasProgress: false, cancellable: false };
  f.__show({ id: 6, title: "Boom", system_id: "snes" });
  f.__fail({ id: 6, title: "Boom", system_id: "snes" }, "download failed");
  assert.equal(f.launchFailureOpen, true);
  assert.equal(f.launchFailEl.hidden, false);
  assert.equal(f.launchProgressRowEl.hidden, true, "failure hides progress");
  assert.equal(f.launchCancelBtn.hidden, true, "failure hides Cancel");
  assert.equal(f.launchLegendRetryEl.hidden, false, "failure legend shows Try again");
  assert.equal(f.launchLegendBackEl.hidden, false, "failure legend shows Back");
  assert.equal(f.launchLegendDownloadsEl.hidden, true);
  assert.equal(f.launchLegendCancelEl.hidden, true);
  assert.equal(f.focus, "retry", "failure keeps Retry focused");

  // Static wiring: progress listener marks game downloads cancellable,
  // Downloads is not blocked by launch, keys and gamepad wired, and the
  // intentional stop path returns to the library with a status line.
  const openDl = js.slice(js.indexOf("async function openDownloads()"), js.indexOf("function closeDownloads()"));
  assert.ok(!openDl.includes("playing"), "openDownloads no longer blocked by Play/download");
  assert.ok(!openDl.includes("settingsBlockedByLaunch"), "openDownloads no longer blocked by launch view");
  assert.ok(js.includes('const key = stopKind === "paused"\n        ? "status.downloadPaused"'), "play catch maps stopped downloads to localized status");
  assert.ok(js.includes('{ cancellable: pct < 100 }'), "download-progress marks the job cancellable");
  assert.ok(js.includes("if (job && job.cancellable) void cancelLaunchDownload();"), "Esc/B cancels the running download");
  assert.ok(js.includes('invoke("cancel_download", { gameId: job.id })'), "Cancel invokes cancel_download");
  assert.ok(js.includes('launchCancelBtn.addEventListener("click"'), "Cancel button wired");
  assert.ok(js.includes("if (document.activeElement === launchCancelBtn"), "gamepad A activates the focused Cancel button");
  assert.ok(js.includes("if (!launchViewEl.hidden) {\n    const target = launchFailureOpen"), "closing Downloads restores launch-view focus");
  const padY = js.slice(js.indexOf("RetroNav.edgePressed(padPrevButtons, pad.buttons, 3)"));
  assert.ok(!padY.slice(0, 220).includes("!playing"), "pad Y is not blocked by Play/download");
  assert.ok(html.includes('id="launch-progress"') && html.includes('id="launch-progress-pct"'), "launch bar + percent markup");
  assert.ok(html.includes('id="launch-cancel"') && html.includes('data-i18n="launch.cancel"'), "launch Cancel button markup");
  assert.ok(html.includes('id="launch-legend-downloads"') && html.includes('id="launch-legend-cancel"'), "running legend hints exist");
  assert.ok(html.includes('aria-label="Download progress" data-i18n-aria-label="aria.launchProgress"'), "progress bar is labelled and localized");
  assert.ok(css.includes(".launch-progress-row") && css.includes("#launch-progress") && css.includes("#launch-cancel"), "launch progress/cancel styling exists");

  // Pure stop-reason helper used by play()'s catch.
  assert.equal(RetroNav.downloadStopKind("Download cancelled"), "cancelled");
  assert.equal(RetroNav.downloadStopKind("Download paused"), "paused");
  assert.equal(RetroNav.downloadStopKind("Download stopped"), "stopped");
  assert.equal(RetroNav.downloadStopKind("network down"), null);
  assert.equal(RetroNav.downloadStopKind(null), null);
});

test("#175/#174 new copy is localized in both languages", () => {
  for (const key of [
    "launch.cancel", "aria.launchProgress",
    "saves.notOnDevice", "saves.subNotOnDevice", "saves.restoreNeedsGame",
    "status.downloadCancelled", "status.downloadPaused", "status.downloadStopped",
  ]) {
    assert.ok(key in I18n.STRINGS.en && key in I18n.STRINGS["pt-BR"], `${key} exists in both languages`);
  }
  I18n.setLang("pt-BR");
  assert.equal(I18n.t("launch.cancel"), "Cancelar download");
  assert.equal(I18n.t("saves.notOnDevice"), "Este jogo ainda não está neste aparelho.");
  assert.match(I18n.t("saves.subNotOnDevice", { title: "Castlevania" }), /^Castlevania · Ainda não está neste aparelho$/);
  assert.match(I18n.t("status.downloadCancelled", { title: "Halo 3" }), /^Download de Halo 3 cancelado\./);
  assert.match(I18n.t("status.downloadPaused", { title: "Halo 3" }), /^Download de Halo 3 pausado\./);
  assert.equal(I18n.t("aria.launchProgress"), "Progresso do download");
  I18n.setLang("en");
});

test("#178 machine id is minted at pairing and first library load and sent on listings", () => {
  const listGamesCmd = mainRs.slice(mainRs.indexOf("async fn list_games("), mainRs.indexOf("/// Read-only local saves"));
  assert.ok(listGamesCmd.includes("saves::ensure_machine_id(&app, &mut cfg);"), "list_games mints/persists the machine id before listing");
  assert.ok(listGamesCmd.indexOf("saves::ensure_machine_id(&app, &mut cfg);") < listGamesCmd.indexOf("library::list_games_for_ui"), "header id is ready before the request");
  const pairCmd = mainRs.slice(mainRs.indexOf("async fn pair_server("), mainRs.indexOf("async fn unpair_server("));
  assert.ok(pairCmd.includes("saves::fill_machine_id(&mut cfg);"), "pairing mints the machine id");
  assert.ok(pairCmd.indexOf("saves::fill_machine_id(&mut cfg);") < pairCmd.indexOf("cfg.save(&config_path"), "pairing persists the machine id with the token");
  assert.ok(libraryRs.includes('request = request.header("x-machine-id", &cfg.machine_id);'), "library listing sends x-machine-id");
  assert.ok(savesRs.includes("pub fn fill_machine_id(cfg: &mut ClientConfig) -> bool"), "fill helper exists");
  assert.ok(savesRs.includes("pub fn ensure_machine_id(app: &AppHandle, cfg: &mut ClientConfig) -> String"), "persist helper exists");
  assert.ok(savesRs.includes("fn fill_machine_id_mints_once_and_keeps_existing()"), "fill helper Rust test exists");
  assert.ok(configRs.includes("fn machine_id_round_trips_in_config()"), "config persistence Rust test exists");
  assert.ok(!mainRs.includes("x-machine-id") && !configRs.includes("x-machine-id"), "header stays owned by library.rs");
});
