// UI/UX audit batch 1 (issues #171, #172, #173, #176, #177).
// Run: node --test client/tests/ui-audit-batch1.test.mjs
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
const nav = readFileSync(join(src, "nav.js"), "utf8");
const css = readFileSync(join(src, "style.css"), "utf8");

// Minimal HTML tag/text walker (no dependencies): collects text nodes
// outside data-i18n elements, <kbd> keycaps, <svg> art and scripts.
class TextWalker {
  constructor() {
    this.stack = [];
    this.remaining = [];
  }
  open(tag, attrs) {
    const voidTags = new Set(["meta", "link", "br", "hr", "img", "input", "path", "rect", "circle", "ellipse",
      "line", "polygon", "source", "track", "wbr", "area", "base", "col", "embed", "param"]);
    if (voidTags.has(tag)) return;
    this.stack.push({ tag, i18n: /\bdata-i18n="/.test(attrs) });
  }
  close(tag) {
    for (let i = this.stack.length - 1; i >= 0; i--) {
      if (this.stack[i].tag === tag) {
        this.stack = this.stack.slice(0, i);
        return;
      }
    }
  }
  text(raw) {
    const text = raw.replace(/&nbsp;/g, " ").replace(/\s+/g, " ").trim();
    if (!text) return;
    const tags = this.stack.map((s) => s.tag);
    if (tags.some((tag) => ["script", "style", "svg", "kbd"].includes(tag))) return;
    if (this.stack.length && this.stack[this.stack.length - 1].i18n) return;
    this.remaining.push(text);
  }
}

function walkHtml(markup) {
  const walker = new TextWalker();
  const token = /<!--[\s\S]*?-->|<\/([a-zA-Z0-9-]+)\s*>|<([a-zA-Z0-9-]+)([^>]*?)(\/?)>|([^<]+)/g;
  let m;
  while ((m = token.exec(markup))) {
    if (m[0].startsWith("<!--")) continue;
    if (m[1]) walker.close(m[1].toLowerCase());
    else if (m[2]) {
      if (m[4] === "/") continue;
      walker.open(m[2].toLowerCase(), m[3] || "");
    } else if (m[5]) walker.text(m[5]);
  }
  return walker.remaining;
}

function decode(text) {
  return String(text)
    .replace(/&amp;/g, "&")
    .replace(/&nbsp;/g, "\u00a0")
    .replace(/&#39;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/<[^>]+>/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

test("#171 every client screen string is translated in both languages and static markup carries hooks", () => {
  const en = I18n.STRINGS.en;
  const pt = I18n.STRINGS["pt-BR"];

  // 1. Every data-i18n hook attribute in the markup resolves, and the
  // English fallback text in the element equals the en table value.
  const attrKeys = new Set();
  for (const m of html.matchAll(/\bdata-i18n(?:-[a-z-]+)?="([^"]+)"/g)) attrKeys.add(m[1]);
  for (const m of html.matchAll(/\bdata-label-key="([^"]+)"/g)) attrKeys.add(m[1]);
  for (const key of attrKeys) {
    assert.ok(key in en, `en has ${key}`);
    assert.ok(key in pt, `pt-BR has ${key}`);
  }
  const elementRe = /<([a-zA-Z0-9]+)([^>]*\bdata-i18n="([^"]+)"[^>]*)>([\s\S]*?)<\/\1>/g;
  let m;
  let elements = 0;
  while ((m = elementRe.exec(html))) {
    elements += 1;
    const key = m[3];
    const fallback = decode(m[4]);
    assert.equal(fallback, String(en[key]).replace(/\s+/g, " ").trim(), `fallback text matches en for ${key}`);
  }
  assert.ok(elements > 150, "markup exposes translated hooks on every screen");

  // 2. No visible static text is left outside a data-i18n element
  // (only brand, clock placeholder, non-translated values and the
  // JS-managed fallback default user name remain).
  const allowed = new Set(["Retro Hub", "--:--", "Player 1", "…", "English", "10 GB", "20 GB", "50 GB", "?"]);
  const remainder = walkHtml(html.replace(/<!doctype[^>]*>/i, "")).filter((text) => !allowed.has(text));
  assert.deepEqual(remainder, [], "no untranslated visible text node in index.html");

  // 3. Every i18n key literal referenced from app.js / nav.js exists
  // in both tables (dynamic prefixes are built from keys elsewhere).
  const dynamicPrefixes = new Set(["pairing.step", "pairing.manual.step"]);
  const used = new Set();
  for (const source of [js, nav]) {
    for (const hit of source.matchAll(/"([a-z][A-Za-z0-9]*(?:\.[A-Za-z0-9]+)+)"/g)) {
      const key = hit[1];
      if (/^(pairing|osk|server|quick|settings|repair|disconnect|legend|common|aria|nav|top|home|time|fact|where|hash|library|loadError|launch|size|downloads|download|options|info|saves|remove|update|conflict|status|play|userPicker|input|letter|profile|language|cache)\b/.test(key)) {
        used.add(key);
      }
    }
  }
  for (const key of used) {
    if (dynamicPrefixes.has(key)) continue;
    assert.ok(key in en && key in pt, `key used in JS exists in both languages: ${key}`);
  }

  // 4. Screen coverage: every post-pairing surface has pt-BR copy.
  const required = [
    "home.games", "home.onThisPc", "home.lastPlayed", "home.nothingPlayed",
    "library.action.play", "library.action.download", "library.action.downloading", "library.action.tryAgain",
    "fact.genre", "where.onDevice", "where.onServer", "hash.checked", "hash.notChecked",
    "options.saves", "options.information", "options.remove",
    "saves.title", "saves.empty", "saves.versions", "saves.versionsEmpty", "saves.restore",
    "remove.title", "remove.keep", "remove.confirm", "remove.note",
    "downloads.title", "downloads.empty.title", "downloads.empty.text",
    "download.state.waiting", "download.state.failed", "downloads.legend.pauseResume",
    "userPicker.title", "userPicker.sub", "userPicker.add", "userPicker.addCard", "userPicker.name", "userPicker.lastUsed",
    "quick.profile", "quick.settings", "quick.storage", "quick.server", "quick.switchUser", "quick.refresh",
    "settings.title", "settings.category.server", "settings.category.storage", "settings.category.profile", "settings.category.about",
    "settings.about.title", "settings.about.version", "settings.about.update", "settings.about.input", "settings.about.check",
    "settings.language", "settings.language.help", "settings.save", "settings.saved", "settings.unsaved",
    "settings.profile.title", "settings.storage.title", "settings.displayName", "settings.music", "settings.uiSounds",
    "loadError.unreachable.title", "loadError.unreachable.tried", "common.retry", "common.openSettings",
    "launch.step.preparing", "launch.step.checking", "launch.step.opening", "launch.tryAgain", "launch.back",
    "launch.downloading", "launch.downloading.xenia", "launch.downloading.ppsspp", "launch.downloading.retroarch",
    "launch.downloading.cores", "conflict.title", "conflict.useLocal", "conflict.useLatest", "conflict.cancel",
    "pairing.manual.title", "pairing.manual.step1", "pairing.manual.step2", "pairing.manual.step3", "pairing.manual.card",
    "legend.open", "legend.browse", "legend.downloads", "legend.refresh", "legend.profile", "legend.options",
    "legend.switchConsole", "legend.letter", "legend.select", "legend.back",
  ];
  for (const key of required) assert.ok(key in en && key in pt, `screen copy exists: ${key}`);

  // 5. Manual sign-in mode has its own heading/steps/card, not the
  // pairing-code copy.
  I18n.setLang("en");
  assert.equal(I18n.t("pairing.manual.card"), "Manual sign-in");
  assert.match(I18n.t("pairing.manual.step1"), /manual sign-in value/i);
  I18n.setLang("pt-BR");
  assert.equal(I18n.t("pairing.manual.card"), "Entrar manualmente");
  assert.match(I18n.t("pairing.manual.title"), /^Entre no seu\nservidor$/);
  assert.match(I18n.t("pairing.manual.step1"), /valor de acesso manual/i);
  assert.equal(I18n.t("home.games", { n: 5 }), "5 jogos");
  assert.equal(I18n.t("library.action.play"), "Jogar");
  assert.equal(I18n.t("where.onServer"), "No servidor");
  assert.equal(I18n.t("downloads.empty.title"), "Nenhum download");
  assert.equal(I18n.t("settings.about.version"), "Versão do aplicativo");
  assert.equal(I18n.t("userPicker.title"), "Quem está jogando?");
  assert.match(I18n.t("loadError.unreachable.tried", { url: "http://x:3000" }), /^Tentei http:\/\/x:3000/);
  assert.ok(js.includes('t(manual ? "pairing.manual.title" : "pairing.title")'), "pairing title swaps by mode");
  assert.ok(js.includes('(manual ? "pairing.manual.step" : "pairing.step") + (i + 1)'), "pairing steps swap by mode");
  assert.ok(js.includes('t(manual\n    ? "pairing.manual.card"'), "pairing card title swaps by mode");
  I18n.setLang("en");
});

test("#171 in-app language choice: saved preference, query override, About row, no pane flips", () => {
  assert.equal(I18n.detectLang("", ["en-US"], "pt-BR"), "pt-BR", "saved choice beats system list");
  assert.equal(I18n.detectLang("?lang=en", ["pt-BR"], "pt-BR"), "en", "?lang= still overrides saved choice");
  assert.equal(I18n.detectLang("?lang=pt-BR", ["en-US"], "en"), "pt-BR");
  assert.equal(I18n.detectLang("", ["en-US"], "bogus"), "en", "unknown saved value falls back to system list");
  assert.equal(I18n.detectLang("", ["pt-BR"], ""), "pt-BR");
  assert.equal(I18n.LANG_STORAGE_KEY, "retro-hub.language");

  const store = new Map();
  globalThis.localStorage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => { store.set(k, String(v)); },
  };
  try {
    assert.equal(I18n.setLanguage("pt-BR"), "pt-BR");
    assert.equal(store.get("retro-hub.language"), "pt-BR");
    assert.equal(I18n.readStoredLang(), "pt-BR");
    assert.equal(I18n.setLanguage("en"), "en");
    assert.equal(store.get("retro-hub.language"), "en");
    assert.equal(I18n.readStoredLang(), "en");
  } finally {
    delete globalThis.localStorage;
    I18n.setLang("en");
  }

  // The language row lives in About (Profile stays within its height).
  const about = html.slice(html.indexOf('data-pane="about"'), html.indexOf('id="menu-help"'));
  const profilePane = html.slice(html.indexOf('data-pane="profile"'), html.indexOf('data-pane="about"'));
  assert.ok(about.includes('id="language-toggle"') && about.includes('id="language-value"'), "language row in About");
  assert.ok(!profilePane.includes('id="language-toggle"'), "no extra row crowded into Profile");
  assert.ok(js.includes('field("language-toggle").addEventListener("click"'), "language row wired");
  assert.ok(js.includes('RetroI18n.setLanguage(lang);'), "choice persisted through setLanguage");
  assert.ok(js.includes('function setCategory(category, animate = true) {'), "categories still re-render");
  // applyLanguage re-paints the chrome after RetroI18n.apply(document), so
  // switching the language while a settings pane is open cannot leave
  // English chrome mixed into a pt-BR pane (or flip "Salvo" back).
  const applyFn = js.slice(js.indexOf("function applyLanguage() {"), js.indexOf("function setAppLanguage(lang) {"));
  assert.ok(applyFn.indexOf("RetroI18n.apply(document)") < applyFn.indexOf("paintMenuChrome();"), "chrome repainted after apply()");
  assert.ok(applyFn.includes("applyPairingText();") && applyFn.includes("renderDownloads();") && applyFn.includes("renderUserPicker();"), "open dynamic surfaces refresh");
  assert.ok(js.includes('saveState.textContent = t("settings." + key);'), "dirty chip follows language");
  assert.ok(js.includes('menuTitle.textContent = menuMode === "profile" ? t("settings.profileTitle") : t("settings.title");'), "title follows language");
  assert.ok(js.includes('saveButton.textContent = menuMode === "profile" ? t("settings.saveProfile") : t("settings.save");'), "save button follows language");
});

test("#171 nav helpers and load errors render pt-BR with i18n active", () => {
  const now = new Date(2026, 11, 12, 15, 0, 0).getTime();
  const at = (y, m, d) => Math.floor(new Date(y, m, d, 9).getTime() / 1000);
  I18n.setLang("pt-BR");
  assert.equal(RetroNav.relativeDayText(at(2026, 11, 12), now), "Hoje");
  assert.equal(RetroNav.relativeDayText(at(2026, 11, 11), now), "Ontem");
  assert.equal(RetroNav.relativeDayText(at(2026, 11, 7), now), "há 5 dias");
  assert.equal(RetroNav.saveCountText(1), "1 save");
  assert.equal(RetroNav.saveCountText(4), "4 saves");
  assert.equal(RetroNav.downloadStateLabel("waiting"), "Aguardando");
  assert.equal(RetroNav.downloadStateLabel("failed"), "Falhou");
  assert.equal(RetroNav.downloadStateLabel("bogus"), null);
  assert.equal(
    RetroNav.downloadSummary([
      { state: "downloading" }, { state: "downloading" }, { state: "waiting" }, { state: "paused" },
    ]),
    "2 baixando · 1 aguardando · 1 pausado",
  );
  assert.deepEqual(
    RetroNav.gameInformationRows({ hash_state: "deferred" }, { systemName: "SNES", here: false }),
    [["Sistema", "SNES"], ["Status", "No servidor"], ["Hash", "Ainda não conferido"]],
  );
  const unreachable = RetroNav.loadErrorScreen(
    "unreachable",
    "Cannot reach the server at http://192.168.2.4:8080. Is retro-hub-server running?",
  );
  assert.equal(unreachable.title, "Não foi possível alcançar o servidor");
  assert.match(unreachable.text, /^Tentei http:\/\/192\.168\.2\.4:8080/);
  const serverError = RetroNav.loadErrorScreen("server_error", "Could not load the library: server answered 500.");
  assert.equal(serverError.title, "Erro no servidor");
  assert.ok(serverError.text.includes("500"));
  assert.match(serverError.text, /^O servidor respondeu/);
  assert.match(RetroNav.launchFailureCopy("falhou").message, /^O jogo não iniciou\./);
  assert.equal(RetroNav.loadErrorCopy("unauthorized").title, "Pareamento expirado ou inválido");
  I18n.setLang("en");
  assert.equal(RetroNav.relativeDayText(at(2026, 11, 12), now), "Today");
  assert.equal(RetroNav.relativeDayText(at(2026, 11, 7), now), "5 days ago");
  assert.equal(RetroNav.downloadStateLabel("waiting"), "Waiting");
  assert.equal(
    RetroNav.downloadSummary([{ state: "downloading" }, { state: "waiting" }, { state: "paused" }]),
    "1 downloading · 1 waiting · 1 paused",
  );
});

test("#172 OSK stacks above every dialog and makes the rest of the page inert", () => {
  assert.ok(css.includes("#osk.console-dialog {\n  z-index: 60;\n}"), "OSK z-index rule above dialogs");
  assert.ok(css.includes("@media (max-width: 1500px) {\n  #osk .osk-panel { width: 94vw; }\n}"), "OSK panel grows at 1280 so the pt-BR legend stays inside it");
  const dialogsRule = css.slice(css.indexOf("#osk.console-dialog, .console-dialog {"), css.indexOf("}", css.indexOf("#osk.console-dialog, .console-dialog {")));
  assert.ok(dialogsRule.includes("z-index: 50;"), "sibling dialogs stay at 50");
  assert.ok(js.includes('function oskSetBackgroundInert(on) {'), "inert helper exists");
  assert.ok(js.includes('const layers = [appEl, ...document.querySelectorAll("body > .console-dialog:not(#osk)")];'), "helper covers app plus all sibling dialogs (user picker)");
  assert.ok(js.includes("layers.forEach((el) => { if (el) el.inert = on; });"), "helper toggles inert on each layer");
  const openFn = js.slice(js.indexOf("function openOsk(input, trigger) {"), js.indexOf("function closeOsk(commit = false) {"));
  assert.ok(openFn.includes("oskSetBackgroundInert(true);"), "opening OSK makes background inert");
  assert.ok(openFn.indexOf("oskSetBackgroundInert(true);") < openFn.indexOf("oskEl.hidden = false;"), "inert set before OSK shows");
  const closeFn = js.slice(js.indexOf("function closeOsk(commit = false) {"), js.indexOf("function oskPress(key) {"));
  assert.ok(closeFn.includes("oskSetBackgroundInert(false);"), "closing OSK restores background");
  assert.ok(closeFn.includes("if (trigger) trigger.focus();"), "focus returns to the trigger control (Name row)");
  assert.ok(closeFn.indexOf("oskSetBackgroundInert(false);") < closeFn.indexOf("if (trigger) trigger.focus();"), "inert cleared before focus returns");

  // Exercise the helper against a fake DOM layer list.
  const sibling = { inert: false };
  const sandbox = {
    appEl: { inert: false },
    document: { querySelectorAll: (sel) => (sel === "body > .console-dialog:not(#osk)" ? [sibling] : []) },
  };
  vm.createContext(sandbox);
  vm.runInContext(js.slice(js.indexOf("function oskSetBackgroundInert(on) {"), js.indexOf("function openOsk(input, trigger) {")) + "\nthis.__set = oskSetBackgroundInert;", sandbox);
  sandbox.__set(true);
  assert.equal(sandbox.appEl.inert, true);
  assert.equal(sibling.inert, true, "sibling dialog (user picker) becomes inert");
  sandbox.__set(false);
  assert.equal(sandbox.appEl.inert, false);
  assert.equal(sibling.inert, false, "sibling dialog is interactive again");
});

test("#173 where-line toggles the SVG hidden attributes for device and server states", () => {
  assert.ok(js.includes('detailWhereDeviceEl.toggleAttribute("hidden", !here);'), "device icon toggles its hidden attribute");
  assert.ok(js.includes('detailWhereServerEl.toggleAttribute("hidden", here);'), "server icon toggles its hidden attribute");
  assert.ok(!js.includes("detailWhereDeviceEl.hidden ="), "no non-reflecting SVG .hidden assignment");
  assert.ok(!js.includes("detailWhereServerEl.hidden ="), "no non-reflecting SVG .hidden assignment");

  function fakeSvg(initiallyHidden) {
    const attrs = new Set(initiallyHidden ? ["hidden"] : []);
    return {
      hasAttribute: (n) => attrs.has(n),
      toggleAttribute: (n, force) => {
        if (force) attrs.add(n);
        else attrs.delete(n);
        return attrs.has(n);
      },
    };
  }
  const sandbox = {
    saveCounts: {},
    startedId: null,
    detailWhereEl: { hidden: true },
    detailWhereTextEl: { textContent: "" },
    detailWhereDeviceEl: fakeSvg(false),
    detailWhereServerEl: fakeSvg(true),
    RetroNav: { saveCountText: (n) => n + " saves" },
    formatSize: () => "8.0 MB",
    t: (key, vars) => vars ? `${vars.where} · ${vars.size}` : key,
  };
  vm.createContext(sandbox);
  vm.runInContext(js.slice(js.indexOf("function renderWhere(game) {"), js.indexOf("function renderFacts(game) {")) + "\nthis.__where = renderWhere;", sandbox);
  sandbox.__where({ id: 1, cached: false, size_bytes: 8388608 });
  assert.equal(sandbox.detailWhereTextEl.textContent, "where.onServer · 8.0 MB");
  assert.equal(sandbox.detailWhereDeviceEl.hasAttribute("hidden"), true, "monitor hidden for a server-only game");
  assert.equal(sandbox.detailWhereServerEl.hasAttribute("hidden"), false, "server icon visible for a server-only game");
  sandbox.__where({ id: 1, cached: true, size_bytes: 8388608 });
  assert.equal(sandbox.detailWhereDeviceEl.hasAttribute("hidden"), false, "monitor visible on this device");
  assert.equal(sandbox.detailWhereServerEl.hasAttribute("hidden"), true, "server icon hidden on this device");
  assert.ok(sandbox.detailWhereTextEl.textContent.startsWith("where.onDevice"));
});

test("#176 Remove row is hidden on server-only games and visibly dimmed when disabled", () => {
  const openSheet = js.slice(js.indexOf("function openOptionsForFocused() {"), js.indexOf("function closeOptionsSheet() {"));
  assert.ok(openSheet.includes("optRemoveBtn.hidden = !here;"), "hidden when the game is not on this device");
  assert.ok(openSheet.includes("optRemoveBtn.disabled = !optionsRemoveEnabled;"), "disabled while a cached download runs");
  const focusable = js.slice(js.indexOf("function optionsFocusable() {"), js.indexOf("function moveOptionsFocus(dir) {"));
  assert.ok(focusable.includes("return optionsRemoveEnabled\n    ? [optPlayBtn, optSavesBtn, optInfoBtn, optRemoveBtn]\n    : [optPlayBtn, optSavesBtn, optInfoBtn];"), "arrow focus skips the row when not removable");
  assert.ok(css.includes("#options-menu-view .option-row:disabled { color: rgb(255 255 255 / .38); cursor: default; }"), "disabled Remove row is visibly dimmed over the menu color rule");
});

test("#177 About has no hardcoded Sample library mode row", () => {
  assert.ok(!html.includes("Sample library"), "no static Sample library row");
  assert.ok(!js.includes("Sample library"), "no JS writes Sample library");
  assert.ok(!nav.includes("Sample library"), "no nav helper text says Sample library");
  const about = html.slice(html.indexOf('data-pane="about"'), html.indexOf('id="menu-help"'));
  assert.ok(!about.includes("<span>Mode</span>"), "Mode row removed from About");
  assert.ok(about.includes('id="update-current-version"') && about.includes('id="update-state"'), "About keeps the real runtime rows");
  assert.ok(about.includes('id="language-toggle"'), "About carries the language row");
});
