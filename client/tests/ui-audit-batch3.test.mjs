// UI/UX audit batch 3 (issue #183) and restored controller art (#191).
// Run: node --test client/tests/ui-audit-batch3.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { createRequire } from "node:module";
import vm from "node:vm";

const require = createRequire(import.meta.url);
const here = dirname(fileURLToPath(import.meta.url));
const src = join(here, "..", "src");
const repo = join(here, "..", "..");
const I18n = require("../src/i18n.js");
const js = readFileSync(join(src, "app.js"), "utf8");
const html = readFileSync(join(src, "index.html"), "utf8");
const css = readFileSync(join(src, "style.css"), "utf8");
const preview = readFileSync(join(here, "..", "build-preview.sh"), "utf8");
const adminApp = readFileSync(join(repo, "server", "admin", "app.js"), "utf8");
const adminCss = readFileSync(join(repo, "server", "admin", "style.css"), "utf8");
const adminRs = readFileSync(join(repo, "server", "src", "admin.rs"), "utf8");
const mainRs = readFileSync(join(repo, "server", "src", "main.rs"), "utf8");
const artSources = readFileSync(join(repo, "ART-SOURCES.md"), "utf8");

test("#191 original controller renders and typeset fallbacks are restored; SVG family is gone", () => {
  const pngSignature = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  for (const id of ["xbox360", "snes", "gba"]) {
    const file = join(src, "controllers", `${id}.png`);
    assert.ok(existsSync(file), `client/src/controllers/${id}.png is restored`);
    const bytes = readFileSync(file);
    assert.deepEqual([...bytes.subarray(0, 8)], pngSignature, `${id}.png is a PNG`);
  }
  assert.ok(!existsSync(join(src, "systems")), "flat SVG system family folder is gone");
  assert.ok(!js.includes("SYSTEM_ART") && !js.includes("systems/"), "client no longer references the SVG family");
  assert.ok(!js.includes("stage-art") && !css.includes("stage-art"), "uniform SVG stage frame is gone");
  const controllers = js.slice(js.indexOf("const CONTROLLERS = {"), js.indexOf("function stageFallback"));
  for (const id of ["xbox360", "snes", "gba"]) {
    assert.ok(controllers.includes(`controllers/${id}.png`), `${id} controller render is mapped`);
  }
  for (const id of ["gb", "gbc", "nds", "psp"]) {
    assert.ok(!controllers.includes(`controllers/${id}.png`), `${id} keeps the typeset fallback`);
  }
  assert.ok(js.includes('photo.className = "stage-photo";'), "client uses the original stage-photo wrapper");
  assert.ok(js.includes('span.style.setProperty("--stage-fallback-color", info.color);'), "fallback keeps the per-system colour tile");
  assert.ok(css.includes(".stage-photo {") && css.includes("--stage-fallback-color"), "original controller placement and fallback CSS restored");
  assert.ok(preview.includes("cp src/controllers/*.png preview-dist/controllers/"), "preview build ships the controller renders again");
  assert.ok(!preview.includes("systems") && !preview.includes(".svg"), "preview no longer ships SVGs");

  // Admin uses the same PNG renders and keeps typeset tiles for the other four systems.
  assert.ok(adminApp.includes("const SYSTEM_PHOTOS = { xbox360: true, snes: true, gba: true };"), "admin photo ids are the shipped three");
  assert.ok(adminApp.includes("hasOwnProperty.call(SYSTEM_PHOTOS, id)"), "admin hasPhoto reads SYSTEM_PHOTOS");
  assert.ok(adminApp.includes("src=\"/admin/assets/' + esc(s.id) + '.png\""), "admin cards request the PNG endpoint");
  assert.ok(!adminApp.includes("SYSTEM_ART") && !adminApp.includes("artHTML") && !adminApp.includes(".svg"), "admin SVG family code is gone");
  assert.ok(adminCss.includes("background: hsl(var(--h, 170) 30% 28%);"), "admin fallback tile keeps its system hue");
  for (const id of ["xbox360", "snes", "gba"]) {
    assert.ok(adminRs.includes(`include_bytes!("../../client/src/controllers/${id}.png")`), `server embeds the ${id} controller PNG`);
  }
  assert.ok(adminRs.includes("strip_suffix(\".png\")") && adminRs.includes("HeaderValue::from_static(\"image/png\")"), "admin asset route serves PNG");
  assert.ok(!adminRs.includes("client/src/systems") && !adminRs.includes("image/svg+xml") && !adminRs.includes(".svg"), "server SVG route is gone");
  assert.ok(mainRs.includes('for system in ["xbox360", "snes", "gba"]'), "server test covers the three PNG renders");
  assert.ok(mainRs.includes('let uri = format!("/admin/assets/{system}.png");'), "server test requests the PNG route");
  assert.ok(!mainRs.includes("/admin/assets/{system}.svg") && !mainRs.includes("nes.svg"), "server test no longer checks SVG assets");
  assert.ok(artSources.includes("## Controller renders") && artSources.includes("`xbox360.png`, `snes.png`, `gba.png`"), "ART-SOURCES describes the original renders");
  assert.ok(!artSources.includes("System art family") && !artSources.includes("client/src/systems"), "ART-SOURCES no longer describes the SVG family");
});

test("#183 Settings use one neutral room palette for every category and pairing", () => {
  const rootBlock = css.slice(css.indexOf(":root {\n  --menu-room:"), css.indexOf("}\n", css.indexOf(":root {\n  --menu-room:")) + 2);
  assert.ok(rootBlock.includes("--menu-room: #161a22;"), "room is the v2 #161a22");
  assert.ok(rootBlock.includes("--menu-surface: #20252f;"), "surface uses palette v2");
  assert.ok(rootBlock.includes("--menu-row: #2d3340;"), "rows use palette v2");
  assert.ok(rootBlock.includes("--menu-edge: #5d6575;"), "border uses palette v2");
  assert.ok(rootBlock.includes("--menu-ink: #ffffff;"), "primary ink is white");
  assert.ok(rootBlock.includes("--menu-muted: rgb(255 255 255 / .76);"), "secondary ink is white 76%");
  assert.ok(!css.includes("data-r5-room"), "no per-category tint overrides remain");
  assert.ok(!js.includes("r5Room") && !js.includes("MENU_ROOMS"), "no per-category room switch remains");
  assert.ok(js.includes('const SETTINGS_ROOM = "#161a22";'), "JS backdrop uses the single room");
  assert.ok(js.includes('setBackdrop(hexToRgb(SETTINGS_ROOM), null, "menu")'), "settings and pairing paint the same room");
  assert.ok(!css.includes("#1d363e") && !css.includes("#a7bcc1"), "pairing controls no longer carry teal hardcodes");
});

test("#183 Save bar only appears on panes with editable drafts; chip follows dirty state", () => {
  assert.ok(html.includes('<div class="menu-save" id="menu-save">'), "save bar has an id for visibility toggling");
  const paneFn = js.slice(js.indexOf("function paneHasSave(category) {"), js.indexOf("function syncSaveBar() {"));
  const syncFn = js.slice(js.indexOf("function syncSaveBar() {"), js.indexOf("function flashSavedChip() {"));
  assert.ok(paneFn.length > 0 && syncFn.length > 0, "save bar helpers found");
  const sandbox = {
    isPaired: true,
    menuCategory: "about",
    saveBar: { hidden: false },
    saveState: { hidden: false, dataset: { dirty: "saved" } },
    saveChipUntil: 0,
  };
  vm.createContext(sandbox);
  vm.runInContext(paneFn + "\n" + syncFn + "\nthis.__pane = paneHasSave; this.__sync = syncSaveBar;", sandbox);
  assert.equal(sandbox.__pane("about"), false, "About has no editable fields");
  assert.equal(sandbox.__pane("storage"), true, "Storage owns drafts");
  assert.equal(sandbox.__pane("profile"), true, "Profile owns drafts");
  sandbox.isPaired = true;
  assert.equal(sandbox.__pane("server"), false, "paired Server is read-only");
  sandbox.isPaired = false;
  assert.equal(sandbox.__pane("server"), true, "unpaired Server has an editable address");
  // About: whole bar hidden even if the shared chip was dirty.
  sandbox.isPaired = true;
  sandbox.menuCategory = "about";
  sandbox.saveState.dataset.dirty = "unsaved";
  sandbox.saveBar.hidden = false;
  sandbox.__sync();
  assert.equal(sandbox.saveBar.hidden, true, "About hides the Save bar");
  assert.equal(sandbox.saveState.hidden, true, "About hides the Saved chip");
  // Paired Server: hidden too.
  sandbox.menuCategory = "server";
  sandbox.__sync();
  assert.equal(sandbox.saveBar.hidden, true, "paired Server hides the Save bar");
  // Storage: bar visible, chip hidden while clean.
  sandbox.menuCategory = "storage";
  sandbox.saveState.dataset.dirty = "saved";
  sandbox.saveChipUntil = 0;
  sandbox.__sync();
  assert.equal(sandbox.saveBar.hidden, false, "Storage keeps the Save button");
  assert.equal(sandbox.saveState.hidden, true, "clean pane hides the Saved chip");
  sandbox.saveState.dataset.dirty = "unsaved";
  sandbox.__sync();
  assert.equal(sandbox.saveState.hidden, false, "editing shows the Unsaved chip");
  sandbox.saveState.dataset.dirty = "saved";
  sandbox.saveChipUntil = Date.now() + 1000;
  sandbox.__sync();
  assert.equal(sandbox.saveState.hidden, false, "successful save flashes Saved for 2.5s");
  sandbox.saveChipUntil = 0;
  sandbox.__sync();
  assert.equal(sandbox.saveState.hidden, true, "after the flash the chip hides again");

  const setCategoryFn = js.slice(js.indexOf("function setCategory("), js.indexOf("function openMenu("));
  const chromeFn = js.slice(js.indexOf("function paintMenuChrome() {"), js.indexOf("// Re-renders the update pane"));
  const configFn = js.slice(js.indexOf("function renderMenuConfig(config) {"), js.indexOf("function menuFeedback("));
  const panelFn = js.slice(js.indexOf("function panelButtons() {"), js.indexOf("function movePanel(dir) {"));
  const saveFn = js.slice(js.indexOf("function saveSettings(event) {"), js.indexOf("function menuFieldError("));
  const setDirtyFn = js.slice(js.indexOf("function setDirty(value, stateKey) {"), js.indexOf("function hasConfigDraft() {"));
  assert.ok(setCategoryFn.includes("syncSaveBar();"), "category changes resync the bar");
  assert.ok(chromeFn.includes("syncSaveBar();"), "language repaint resyncs the bar");
  assert.ok(configFn.includes("syncSaveBar();"), "pairing state changes resync the bar");
  assert.ok(panelFn.includes("if (saveBar && !saveBar.hidden && !saveButton.disabled) rows.push(saveButton);"), "focus skips the hidden Save button");
  assert.ok(saveFn.includes("flashSavedChip();"), "saving flashes the Saved chip");
  assert.ok(setDirtyFn.includes("syncSaveBar();"), "dirty changes resync the bar");
  assert.ok(css.includes(".menu-surface:has(.menu-pane[data-pane=\"about\"]:not([hidden])) {\n  display: flex;\n  flex-direction: column;\n  height: calc(604 * var(--u));"), "About card returns to the standard height");
  assert.ok(css.includes(":has(#update-notes:not([hidden]), #update-detail:not([hidden]), #update-progress:not([hidden]))"), "About grows only while update details need room");
  assert.ok(!css.includes("#settings:has(.menu-pane[data-pane=\"about\"]:not([hidden])) .menu-save"), "About no longer insets a Save row");
});

test("#183 manual sign-in copy and localised back label are already covered (#171 check)", () => {
  const pairingCopy = js.slice(js.indexOf("function paintPairingCopy() {"), js.indexOf("function applyPairingText() {"));
  assert.ok(pairingCopy.includes('pairingTitleEl.textContent = t(manual ? "pairing.manual.title" : "pairing.title")'), "manual heading swaps");
  assert.ok(pairingCopy.includes('t((manual ? "pairing.manual.step" : "pairing.step") + (i + 1))'), "manual steps swap");
  assert.ok(pairingCopy.includes('t(manual\n    ? "pairing.manual.card"'), "manual card title swaps");
  assert.ok(pairingCopy.includes('t(manual ? "pairing.manual.submit" : "pairing.submit")'), "manual submit label swaps");
  const backFn = js.slice(js.indexOf("function syncMenuBackLabel() {"), js.indexOf("function renderCacheInfo(cfg) {"));
  assert.ok(backFn.includes('t("nav.systems")') && backFn.includes('t("nav.library")') && backFn.includes('t("settings.backPairing")'), "back label is localized");
  assert.ok(html.includes('<span id="menu-back-label" data-i18n="nav.systems">Systems</span>'), "back label carries its translation hook");
  for (const key of ["pairing.manual.title", "pairing.manual.card", "pairing.manual.step1", "nav.systems", "settings.backPairing"]) {
    for (const lang of ["en", "pt-BR"]) {
      assert.ok(I18n.STRINGS[lang] && I18n.STRINGS[lang][key], `${lang} has ${key}`);
    }
  }
  I18n.setLang("pt-BR");
  assert.equal(I18n.t("nav.systems"), "Sistemas");
  I18n.setLang("en");
});
