// UI/UX audit batch 3 (issues #182, #183).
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

const SYSTEMS = ["xbox360", "snes", "gba", "gb", "gbc", "nds", "psp"];

test("#182 one original SVG system art family ships locally for all seven systems", () => {
  assert.ok(!existsSync(join(src, "controllers")), "old controller photo folder is gone");
  assert.ok(!js.includes("CONTROLLERS") && !js.includes("controllers/"), "client no longer references photo cutouts");
  assert.ok(!js.includes("stage-photo") && !css.includes("stage-photo"), "photo placement CSS is gone");
  assert.ok(!css.includes("--stage-fallback-color"), "colour-per-system letter tile styling is gone");
  const art = js.slice(js.indexOf("const SYSTEM_ART = {"), js.indexOf("function stageFallback"));
  for (const id of SYSTEMS) {
    const file = join(src, "systems", `${id}.svg`);
    assert.ok(existsSync(file), `client/src/systems/${id}.svg ships locally`);
    const svg = readFileSync(file, "utf8");
    assert.ok(svg.includes('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 560 400">'), `${id}: family viewBox`);
    // One shared flat palette: light shell, mid shade, dark detail, glass ink.
    for (const token of ["#eef1f5", "#c9d1db", "#9aa5b4", "#2d3340"]) {
      assert.ok(svg.includes(token), `${id}: uses shared palette token ${token}`);
    }
    assert.ok(!/<script|<image|<text|xlink:href|href=|url\(/i.test(svg), `${id}: static original drawing, no scripts, text or external refs`);
    assert.ok(!/Nintendo|Xbox|PlayStation|Sony|Microsoft|SEGA/i.test(svg), `${id}: no maker names or brand marks`);
    assert.ok(art.includes(`${id}: "systems/${id}.svg"`), `client maps ${id} to its SVG`);
  }
  assert.ok(js.includes("const artSrc = SYSTEM_ART[sys.id];"), "stage uses the shared art map");
  assert.ok(js.includes('art.className = "stage-art";'), "stage wraps the SVG in one uniform frame");
  assert.ok(css.includes(".stage-art {") && css.includes("width: calc(var(--u) * 650);"), "uniform stage art frame");
  assert.ok(js.includes('span.className = "stage-fallback";') && !js.includes("stage-fallback-color"), "unknown systems get a neutral fallback");
  assert.ok(css.includes("background: #20252f;") && css.includes("border: 1px solid #5d6575;"), "fallback plate matches the neutral family");
  assert.ok(preview.includes("cp src/systems/*.svg preview-dist/systems/"), "preview build ships the SVG family");
  assert.ok(!preview.includes("controllers"), "preview build no longer copies controller photos");

  // Admin reuses the very same files through the embedded SVG endpoint.
  assert.ok(
    adminApp.includes("const SYSTEM_ART = { xbox360: true, snes: true, gba: true, gb: true, gbc: true, nds: true, psp: true };"),
    "admin lists the same seven systems",
  );
  assert.ok(adminApp.includes("src=\"/admin/assets/' + esc(system.id) + '.svg\""), "admin cards request the shared SVG endpoint");
  assert.ok(adminApp.includes("function artHTML(system) {"), "admin has one art renderer for home cards and platform headers");
  assert.ok(adminApp.includes('tilesHTML(rows)') && adminApp.includes('artHTML(s)'), "home cards use the family");
  assert.ok(adminApp.includes("pPlatform(p[1])") && adminApp.includes('class="phead"><div class="pimg">\' + artHTML(s)'), "platform header uses the family");
  assert.ok(!adminApp.includes("SYSTEM_PHOTOS") && !adminApp.includes("hasPhoto") && !adminApp.includes("controllers/"), "admin drops photos and the photo flag");
  assert.ok(!adminCss.includes("hsl(var(--h, 170) 30% 28%)"), "fallback tile is neutral, not a coloured letter square");
  for (const id of SYSTEMS) {
    assert.ok(adminRs.includes(`include_str!("../../client/src/systems/${id}.svg")`), `admin embeds the client SVG for ${id}`);
  }
  assert.ok(!adminRs.includes("controllers/") && !adminRs.includes("include_bytes!"), "no controller photos remain in the server");
  assert.ok(adminRs.includes("HeaderValue::from_static(\"image/svg+xml\")"), "SVG endpoint says image/svg+xml");
  assert.ok(mainRs.includes('for system in ["xbox360", "snes", "gba", "gb", "gbc", "nds", "psp"]'), "server test covers the seven SVGs");
  assert.ok(!mainRs.includes("/admin/assets/{system}.png") || !adminRs.includes("strip_suffix(\".png\")"), "PNG asset route is gone");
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
