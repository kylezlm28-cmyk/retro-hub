// Unit tests for the admin S1 pure helpers (server/admin/i18n.js
// and server/admin/logic.js).
// Run: node --test server/admin/tests/admin.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const require = createRequire(import.meta.url);
const I18n = require("../i18n.js");
const Logic = require("../logic.js");

test("pickLanguage prefers pt-BR from the browser list, en otherwise", () => {
  assert.equal(I18n.pickLanguage(["pt-BR", "en"]), "pt-BR");
  assert.equal(I18n.pickLanguage(["en-US", "pt-BR"]), "pt-BR");
  assert.equal(I18n.pickLanguage(["pt"], ), "pt-BR");
  assert.equal(I18n.pickLanguage(["en-US", "de"]), "en");
  assert.equal(I18n.pickLanguage([]), "en");
  assert.equal(I18n.pickLanguage(undefined), "en");
  assert.equal(I18n.pickLanguage(["en"], "pt-BR"), "pt-BR", "explicit override wins");
  assert.equal(I18n.pickLanguage(["pt-BR"], "en"), "en", "explicit override wins");
});

test("EN and pt-BR tables carry exactly the same keys, none empty", () => {
  const en = Object.keys(I18n.STRINGS.en).sort();
  const pt = Object.keys(I18n.STRINGS["pt-BR"]).sort();
  assert.deepEqual(pt, en);
  for (const lang of ["en", "pt-BR"]) {
    for (const [key, value] of Object.entries(I18n.STRINGS[lang])) {
      assert.ok(String(value).trim().length > 0, `${lang}.${key} is empty`);
    }
  }
  // The strings S1 actually renders exist in both languages.
  const { t } = I18n.createTranslator("pt-BR");
  assert.equal(t("platforms.title"), "Plataformas");
  assert.equal(t("cover.image"), "Imagem de capa");
  assert.equal(t("prov.title"), "Título");
  assert.equal(I18n.createTranslator("en").t("prov.title"), "Title");
  assert.equal(I18n.createTranslator("en").t("platforms.title"), "Platforms");
  assert.equal(I18n.createTranslator("fr").t("platforms.title"), "Platforms", "unknown lang falls back to en");
});

test("gamesCount and formatSize localize, pt-BR uses a decimal comma", () => {
  assert.equal(I18n.gamesCount(0, "en"), "0 games");
  assert.equal(I18n.gamesCount(1, "en"), "1 game");
  assert.equal(I18n.gamesCount(1, "pt-BR"), "1 jogo");
  assert.equal(I18n.gamesCount(42, "pt-BR"), "42 jogos");
  assert.equal(I18n.formatSize(1536 * 1024 * 1024, "en"), "1.5 GB");
  assert.equal(I18n.formatSize(1536 * 1024 * 1024, "pt-BR"), "1,5 GB");
  assert.equal(I18n.formatSize(512, "en"), "512 B");
});

const SYSTEMS = [
  { id: "xbox360", name: "Xbox 360" },
  { id: "snes", name: "Super Nintendo" },
  { id: "gba", name: "Game Boy Advance" },
];
const GAMES = [
  { id: 1, system_id: "snes", title: "Aster Adventure", size_bytes: 4096, year: 1994 },
  { id: 2, system_id: "snes", title: "Chrono-ish", size_bytes: 2048, year: 1995 },
  { id: 3, system_id: "xbox360", title: "Halo-ish", size_bytes: 8192, year: null },
];

test("summarizeSystems counts games and bytes per system, zero when empty", () => {
  const rows = Logic.summarizeSystems(SYSTEMS, GAMES);
  assert.equal(rows.length, 3);
  const snes = rows.find((r) => r.system.id === "snes");
  assert.equal(snes.count, 2);
  assert.equal(snes.bytes, 6144);
  const gba = rows.find((r) => r.system.id === "gba");
  assert.equal(gba.count, 0);
  assert.equal(gba.bytes, 0);
  assert.equal(Logic.totalBytes(GAMES), 14336);
  assert.equal(Logic.totalBytes([]), 0);
});

test("filtering matches titles and system names, case-insensitively", () => {
  assert.equal(Logic.filterByTitle(GAMES, "AST").length, 1);
  assert.equal(Logic.filterByTitle(GAMES, " ").length, 3, "blank filter keeps all");
  const rows = Logic.summarizeSystems(SYSTEMS, GAMES);
  assert.equal(Logic.filterSystems(rows, "super").length, 1);
  assert.equal(Logic.filterSystems(rows, "zzz").length, 0);
});

test("sorting games by name/year/size, missing year sorts as 0", () => {
  const byName = Logic.sortGames(GAMES, "name", 1).map((g) => g.title);
  assert.deepEqual(byName, ["Aster Adventure", "Chrono-ish", "Halo-ish"]);
  const byYearDesc = Logic.sortGames(GAMES, "year", -1).map((g) => g.title);
  assert.deepEqual(byYearDesc, ["Chrono-ish", "Aster Adventure", "Halo-ish"]);
  const bySize = Logic.sortGames(GAMES, "size", 1).map((g) => g.title);
  assert.deepEqual(bySize, ["Chrono-ish", "Aster Adventure", "Halo-ish"]);
  // Inputs are not mutated.
  assert.equal(GAMES[0].title, "Aster Adventure");
});

test("sorting platform summaries by name, games and size", () => {
  const rows = Logic.summarizeSystems(SYSTEMS, GAMES);
  assert.equal(Logic.sortSummaries(rows, "games")[0].system.id, "snes");
  assert.equal(Logic.sortSummaries(rows, "size")[0].system.id, "xbox360");
  assert.equal(Logic.sortSummaries(rows, "name")[0].system.id, "gba");
});

test("esc escapes all five HTML-special characters including the single quote", () => {
  assert.equal(Logic.esc(`a&<b>"c'd`), "a&amp;&lt;b&gt;&quot;c&#39;d");
  assert.equal(Logic.esc(null), "");
  assert.equal(Logic.esc(42), "42");
});

test("filesCount pluralizes in both languages", () => {
  assert.equal(I18n.filesCount(0, "en"), "0 files");
  assert.equal(I18n.filesCount(1, "en"), "1 file");
  assert.equal(I18n.filesCount(1, "pt-BR"), "1 arquivo");
  assert.equal(I18n.filesCount(3, "pt-BR"), "3 arquivos");
});

test("needsAttention: unmatched games only (S4), summaries count them", () => {
  assert.equal(Logic.needsAttention({}), true);
  assert.equal(Logic.needsAttention({ metadata_source: null, cover: null }), true);
  assert.equal(Logic.needsAttention({ metadata_source: "Hasheous" }), false);
  assert.equal(Logic.needsAttention({ metadata_source: "No-Intro DAT" }), false);
  assert.equal(Logic.needsAttention({ cover: "/api/games/1/image/cover" }), false);
  const games = [
    ...GAMES,
    { id: 4, system_id: "snes", title: "Matched", size_bytes: 1, metadata_source: "Hasheous" },
  ];
  const rows = Logic.summarizeSystems(SYSTEMS, games);
  assert.equal(rows.find((r) => r.system.id === "snes").attention, 2);
  assert.equal(rows.find((r) => r.system.id === "xbox360").attention, 1);
  assert.equal(rows.find((r) => r.system.id === "gba").attention, 0);
});

test("attentionCount pluralizes in both languages", () => {
  assert.equal(I18n.attentionCount(1, "en"), "1 needs attention");
  assert.equal(I18n.attentionCount(3, "en"), "3 need attention");
  assert.equal(I18n.attentionCount(1, "pt-BR"), "1 precisa de atenção");
  assert.equal(I18n.attentionCount(3, "pt-BR"), "3 precisam de atenção");
});

test("hashStatus verifies only from a reported SHA-256 (issue #84)", () => {
  const sha = "a".repeat(64);
  assert.equal(Logic.hashStatus({ sha256: sha, hash_state: "done" }), "verified");
  assert.equal(Logic.hashStatus({ sha256: sha }), "verified");
  assert.equal(Logic.hashStatus({ sha256: null, hash_state: "deferred" }), "deferred");
  assert.equal(Logic.hashStatus({ sha256: "", hash_state: "done" }), "none");
  assert.equal(Logic.hashStatus({ hash_state: "done" }), "none");
  // A matched source without a hash is never verified.
  assert.equal(Logic.hashStatus({ metadata_source: "Hasheous" }), "none");
  assert.equal(Logic.hashStatus(null), "none");
  assert.equal(Logic.hashStatus(undefined), "none");
});

test("nextTabIndex wraps arrows and jumps with Home/End (issue #84)", () => {
  assert.equal(Logic.nextTabIndex(0, 3, "ArrowRight"), 1);
  assert.equal(Logic.nextTabIndex(2, 3, "ArrowRight"), 0, "wraps past the end");
  assert.equal(Logic.nextTabIndex(0, 3, "ArrowLeft"), 2, "wraps before the start");
  assert.equal(Logic.nextTabIndex(1, 3, "ArrowDown"), 2);
  assert.equal(Logic.nextTabIndex(1, 3, "ArrowUp"), 0);
  assert.equal(Logic.nextTabIndex(2, 3, "Home"), 0);
  assert.equal(Logic.nextTabIndex(0, 3, "End"), 2);
  assert.equal(Logic.nextTabIndex(1, 3, "Enter"), 1, "other keys stay put");
  assert.equal(Logic.nextTabIndex(5, 3, "ArrowRight"), 0, "out-of-range current clamps first");
  assert.equal(Logic.nextTabIndex(0, 0, "ArrowRight"), 0);
  assert.equal(Logic.nextTabIndex(0, 1, "ArrowRight"), 0);
});

test("providerDisplay: unwired/disabled are off, never working (issue #92)", () => {
  assert.equal(Logic.providerDisplay({ id: "igdb", enabled: false, keyed: false, status: "Not wired up on this server" }).state, "not-wired");
  assert.equal(Logic.providerDisplay({ enabled: false, keyed: true, status: "Disabled" }).state, "off");
  assert.equal(Logic.providerDisplay({ enabled: true, keyed: false, status: "Enabled" }).state, "on");
  assert.equal(Logic.providerDisplay({ enabled: true, keyed: true, status: "Enabled" }).state, "on-keyed");
  assert.equal(Logic.providerDisplay(null).state, "off");
  assert.equal(Logic.providerDisplay({}).state, "off");
});

test("verifiedSha256 renders a hash only under the verified state (#90 item 2)", () => {
  const sha = "b".repeat(64);
  // Stale stored hash while unverified (deferred/done-without): never rendered.
  assert.equal(Logic.verifiedSha256({ sha256: sha }, { state: "unverified", hash_state: "deferred", sha256: sha }), null);
  assert.equal(Logic.verificationState({ sha256: sha }, { state: "unverified", hash_state: "done", sha256: sha }), "unverified");
  // Verified state with a hash: rendered (verification wins, game is fallback).
  assert.equal(Logic.verifiedSha256({ sha256: sha }, { state: "verified", hash_state: "done", sha256: sha }), sha);
  assert.equal(Logic.verifiedSha256({}, { state: "verified", sha256: sha }), sha);
  // Verified state without any hash is not verified either.
  assert.equal(Logic.verifiedSha256({ sha256: null }, { state: "verified", sha256: null }), null);
  // No verification object: fall back to the game hash status.
  assert.equal(Logic.verifiedSha256({ sha256: sha, hash_state: "done" }, null), sha);
  assert.equal(Logic.verifiedSha256({ sha256: null, hash_state: "deferred" }, undefined), null);
});

test("mediaPresent: detail.media overrides a stale game.cover (Low 2)", () => {
  const game = { cover: "/api/games/1/image/cover", art: "/api/games/1/image/art" };
  const deleted = { media: [{ kind: "cover", present: false }, { kind: "art", present: false }] };
  assert.equal(Logic.mediaPresent(deleted, "cover", game), false, "deleted sidecar is not present");
  assert.equal(Logic.mediaPresent(deleted, "art", game), false);
  const real = { media: [{ kind: "cover", present: true, path: "/api/games/1/image/cover" }] };
  assert.equal(Logic.mediaPresent(real, "cover", { cover: null }), true);
  // No media entry: fall back to the game fields.
  assert.equal(Logic.mediaPresent({ media: [] }, "cover", game), true);
  assert.equal(Logic.mediaPresent(null, "cover", game), true);
  assert.equal(Logic.mediaPresent(null, "cover", { cover: null }), false);
  assert.equal(Logic.mediaPresent(null, "art", game), true);
});

test("searchGames matches title, system, genre and developer; blank keeps all", () => {
  const games = [
    { id: 1, system_id: "snes", title: "Aster Adventure", genre: "RPG", developer: "Studio A" },
    { id: 2, system_id: "gba", title: "Moon Kart", genre: "Racing" },
  ];
  assert.equal(Logic.searchGames(games, "aster").length, 1);
  assert.equal(Logic.searchGames(games, "SUPER", SYSTEMS).length, 1, "system name matches");
  assert.equal(Logic.searchGames(games, "gba", SYSTEMS).length, 1, "system id matches");
  assert.equal(Logic.searchGames(games, "racing").length, 1, "genre matches");
  assert.equal(Logic.searchGames(games, "studio").length, 1, "developer matches");
  assert.equal(Logic.searchGames(games, "  ").length, 2);
  assert.equal(Logic.searchGames(games, "zzz").length, 0);
});

test("recentGames orders by modified_unix and skips missing timestamps", () => {
  const games = [
    { title: "Old", modified_unix: 100 },
    { title: "NoTime", modified_unix: 0 },
    { title: "New", modified_unix: 300 },
    { title: "Mid" },
  ];
  assert.deepEqual(Logic.recentGames(games, 8).map((g) => g.title), ["New", "Old"]);
  assert.deepEqual(Logic.recentGames(games, 1).map((g) => g.title), ["New"]);
  assert.deepEqual(Logic.recentGames([], 8), []);
});

test("CSS pins the 152px card cap, 2 columns at 375px and the table wrapper (Low 3)", () => {
  const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "style.css"), "utf8");
  assert.match(css, /\.grid \{[^}]*repeat\(auto-fill, minmax\(0, 152px\)\)/, "152px card cap");
  assert.match(css, /@media \(max-width: 480px\) \{\s*\.grid \{ grid-template-columns: repeat\(2, minmax\(0, 152px\)\); \}/, "2 columns at 375px viewport");
  assert.match(css, /\.tblwrap \{ overflow-x: auto;/, "table wrapper scrolls horizontally");
  assert.match(css, /\.coverimg \{[^}]*object-fit: contain;/, "covers letterbox whole, never crop (#116)");
  assert.ok(!/\.coverimg \{[^}]*object-fit: cover;/.test(css), "no cover-crop on tiles");
});

test("app.js uses plain nav section strips and panel focus, no tab roles (Lows 1+4)", () => {
  const app = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "app.js"), "utf8");
  assert.ok(!app.includes('role="tab"'), "no role=tab on links");
  assert.ok(!app.includes('role="tablist"'), "no tablist");
  assert.ok(!app.includes("aria-selected"), "no aria-selected");
  assert.ok(app.includes("data-panel"), "tab activation focuses the panel");
  assert.ok(app.includes("/admin/api/providers"), "Fontes consumes the providers endpoint");
  assert.ok(app.includes("providerDisplay"), "unwired providers render as off via providerDisplay");
});

test("hash wording no longer implies a known-dump match (Low 5)", () => {
  assert.equal(I18n.createTranslator("en").t("hash.verified"), "SHA-256 recorded");
  assert.equal(I18n.createTranslator("pt-BR").t("hash.verified"), "SHA-256 registrado");
  assert.ok(!I18n.createTranslator("en").t("meta.verificationHint").includes("Verified only"));
});

test("searchQueryFromHash reads ?q= only on the search route (#110)", () => {
  assert.equal(Logic.searchQueryFromHash("#/search?q=mario"), "mario");
  assert.equal(Logic.searchQueryFromHash("#/search?q="), "");
  assert.equal(Logic.searchQueryFromHash("#/search?q=star%20kart&x=1"), "star kart");
  assert.equal(Logic.searchQueryFromHash("#/search"), null);
  assert.equal(Logic.searchQueryFromHash("#/platforms?q=mario"), null);
  assert.equal(Logic.searchQueryFromHash("#/home"), null);
  assert.equal(Logic.searchQueryFromHash(""), null);
});

test("metadata grid keeps a gap between label and value (#110 smoke)", () => {
  const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "style.css"), "utf8");
  assert.match(css, /\.kv \{[^}]*grid-template-columns: 160px 1fr; column-gap: 16px;/, "kv label/value gap");
  const app = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "app.js"), "utf8");
  assert.ok(app.includes("Logic.searchQueryFromHash(location.hash)"), "search route applies ?q=");
  assert.ok(app.includes("appliedSearchQ"), "re-renders do not re-apply ?q= over typing");
});

test("letterOf buckets titles for the letter rail", () => {
  assert.equal(Logic.letterOf("Halo-ish"), "H");
  assert.equal(Logic.letterOf("The Legend"), "L", "leading article is skipped");
  assert.equal(Logic.letterOf("1942"), "#");
});

test("login/setup pages are bilingual via the shared table (#122, #157)", () => {
  const en = I18n.createTranslator("en");
  const pt = I18n.createTranslator("pt-BR");
  assert.equal(en.t("auth.signIn"), "Sign in");
  assert.equal(pt.t("auth.signIn"), "Entrar");
  assert.equal(en.t("auth.username"), "Username");
  assert.equal(pt.t("auth.username"), "Usuário");
  assert.equal(en.t("auth.password"), "Password");
  assert.equal(pt.t("auth.password"), "Senha");
  assert.equal(en.t("auth.setupHeading"), "Create the admin account");
  assert.equal(pt.t("auth.setupHeading"), "Crie a conta de administrador");
  assert.equal(en.t("auth.passwordRule"), "At least 5 characters.");
  assert.equal(pt.t("auth.passwordRule"), "Pelo menos 5 caracteres.");
  assert.equal(en.t("auth.passwordStrongerHint"), "A longer password is stronger.");
  assert.equal(pt.t("auth.passwordStrongerHint"), "Uma senha mais longa é mais forte.");
  assert.equal(en.t("auth.createAccount"), "Create admin account and sign in");
  assert.equal(pt.t("auth.createAccount"), "Criar conta e entrar");
  assert.equal(pt.t("auth.unreachable"), "Não foi possível alcançar o servidor. Ele está em execução?");
  assert.equal(en.t("auth.genericFailure"), "Sign-in failed.");
  assert.equal(pt.t("auth.genericFailure"), "Falha ao entrar.");
  assert.equal(en.t("auth.errorPasswordShort"), "Password must be at least 5 characters.");
  assert.equal(pt.t("auth.errorInvalidLogin"), "Usuário ou senha incorretos.");
  // The setup-code flow is gone: no old keys or copy remain.
  assert.equal(en.t("auth.setupCode"), "auth.setupCode");
  assert.equal(en.t("auth.setPassword"), "auth.setPassword");
  for (const lang of ["en", "pt-BR"]) {
    for (const [key, value] of Object.entries(I18n.STRINGS[lang])) {
      assert.ok(!/setup code|código de configuração/i.test(String(value)), `${lang}.${key} still mentions a setup code`);
    }
  }
  // Both pages load i18n.js before auth.js, mark every string
  // with data-i18n, and carry no inline script/style (CSP).
  const dir = dirname(fileURLToPath(import.meta.url));
  for (const page of ["login.html", "setup.html"]) {
    const html = readFileSync(join(dir, "..", page), "utf8");
    assert.ok(html.includes('src="/admin/i18n.js"'), `${page} loads i18n.js`);
    assert.ok(html.includes('src="/admin/auth.js"'), `${page} loads auth.js`);
    assert.ok(
      html.indexOf("/admin/i18n.js") < html.indexOf("/admin/auth.js"),
      `${page} loads i18n.js before auth.js`,
    );
    assert.ok(html.includes("data-i18n"), `${page} marks strings for translation`);
    assert.ok(!/<script>(?![^>]*\bsrc=)/.test(html), `${page} has no inline script`);
    assert.ok(!html.includes("<script>"), `${page} has no bare inline script tag`);
    assert.ok(!html.includes('style="'), `${page} has no inline style`);
    assert.ok(!html.includes("setup-code"), `${page} has no setup code field`);
    assert.ok(!/setup code/i.test(html), `${page} has no setup code copy`);
  }
  const login = readFileSync(join(dir, "..", "login.html"), "utf8");
  assert.ok(login.includes('id="login-username"'), "login asks for username");
  assert.ok(login.includes('id="login-password"'), "login asks for password");
  const setup = readFileSync(join(dir, "..", "setup.html"), "utf8");
  assert.ok(setup.includes('id="setup-username"'), "setup asks for username");
  assert.ok(setup.includes('id="setup-password"'), "setup asks for password");
  assert.ok(
    setup.includes('minlength="5"') &&
      setup.includes('aria-describedby="setup-password-rule setup-password-hint"') &&
      setup.includes('id="setup-password-rule"') &&
      setup.includes('data-i18n="auth.passwordRule"'),
    "setup shows the 5-character rule next to the password field",
  );
  assert.ok(
    setup.includes('id="setup-password-hint"') &&
      setup.includes('data-i18n="auth.passwordStrongerHint"'),
    "setup shows the non-blocking longer-is-stronger hint",
  );
  assert.ok(
    setup.indexOf('id="setup-password"') < setup.indexOf('id="setup-password-rule"') &&
      setup.indexOf('id="setup-password-rule"') < setup.indexOf('id="setup-password-hint"'),
    "rule and hint sit right after the password input",
  );
  const auth = readFileSync(join(dir, "..", "auth.js"), "utf8");
  assert.ok(auth.includes("RetroAdminI18n"), "auth.js uses the shared i18n table");
  assert.ok(auth.includes("pickLanguage"), "auth.js picks the language like app.js");
  assert.ok(auth.includes("data-i18n"), "auth.js applies data-i18n strings");
  assert.ok(auth.includes("auth.unreachable"), "auth.js localizes the unreachable error");
  assert.ok(auth.includes('document.getElementById("login-username")'), "login reads the username field");
  assert.ok(auth.includes('document.getElementById("setup-username")'), "setup reads the username field");
  assert.ok(!auth.includes("setup-code"), "auth.js no longer reads a setup code");
  assert.ok(!/\bcode\s*:/.test(auth), "auth.js no longer posts a code field");
  assert.ok(auth.includes("auth.errorInvalidLogin"), "login errors map to localized copy");
});

test("GB/GBC admin entries: short codes and hues, no shipped photo yet (#119)", () => {
  const dir = dirname(fileURLToPath(import.meta.url));
  const app = readFileSync(join(dir, "..", "app.js"), "utf8");
  const css = readFileSync(join(dir, "..", "style.css"), "utf8");
  assert.ok(app.includes('gb: { short: "GB" }'), "GB short code");
  assert.ok(app.includes('gbc: { short: "GBC" }'), "GBC short code");
  assert.ok(css.includes(".hue-gb { --h: 95; }"), "GB hue");
  assert.ok(css.includes(".hue-gbc { --h: 42; }"), "GBC hue");
  // hasPhoto is decoupled from SYSTEM_META: only ids with a
  // shipped PNG may request /admin/assets/<id>.png (gb/gbc stay
  // on the typeset tile until the art license is decided).
  assert.ok(app.includes("const SYSTEM_PHOTOS = { xbox360: true, snes: true, gba: true };"), "photo ids are the shipped three");
  assert.ok(app.includes("hasOwnProperty.call(SYSTEM_PHOTOS, id)"), "hasPhoto reads SYSTEM_PHOTOS");
  assert.ok(!app.includes("hasOwnProperty.call(SYSTEM_META, id)"), "hasPhoto no longer keys off meta presence");
  // DS (#26): typeset tile like GB/GBC, no photo (no new art).
  assert.ok(app.includes('nds: { short: "NDS" }'), "NDS short code");
  assert.ok(css.includes(".hue-nds { --h: 4; }"), "NDS hue");
  assert.ok(!app.includes("nds: true"), "NDS has no shipped photo");
  // PSP (#26): typeset tile like GB/GBC/NDS, no shipped photo.
  assert.ok(app.includes('psp: { short: "PSP" }'), "PSP short code");
  assert.ok(css.includes(".hue-psp { --h: 210; }"), "PSP hue");
  assert.ok(!app.includes("psp: true"), "PSP has no shipped photo");
});

test("manual cover controls: strings in both languages, upload + remove wired (#7)", () => {
  for (const lang of ["en", "pt-BR"]) {
    const { t } = I18n.createTranslator(lang);
    for (const key of ["cover.sectionTitle", "cover.hint", "cover.apply", "cover.remove", "cover.manualNow", "cover.applied", "cover.removed", "cover.failed", "cover.noFile"]) {
      assert.notEqual(t(key), key, `${lang} has ${key}`);
      assert.ok(t(key).trim().length > 0, `${lang}.${key} is not empty`);
    }
  }
  assert.equal(I18n.createTranslator("en").t("cover.apply"), "Apply cover");
  assert.equal(I18n.createTranslator("pt-BR").t("cover.apply"), "Aplicar capa");
  const dir = dirname(fileURLToPath(import.meta.url));
  const app = readFileSync(join(dir, "..", "app.js"), "utf8");
  // The Metadata tab carries the cover section and controls,
  // and writes go to the session+CSRF cover endpoint.
  assert.ok(app.includes("coverControlsHTML(game)"), "cover controls render in the Metadata tab");
  assert.ok(app.includes('"/admin/api/games/" + id + "/cover"'), "cover endpoint used");
  assert.ok(app.includes('id="cover-file"'), "file input present");
  assert.ok(app.includes('id="cover-apply"'), "apply button present");
  assert.ok(app.includes('id="cover-remove"'), "remove button present");
  assert.ok(app.includes('accept="image/png,image/jpeg,image/webp"'), "picker limited to the sniffable types");
  assert.ok(app.includes('coverWrite(id, "PUT"'), "apply writes with PUT");
  assert.ok(app.includes('coverWrite(id, "DELETE"'), "remove writes with DELETE");
  assert.ok(app.includes('"x-admin-csrf": csrfToken()') || app.includes('"x-admin-csrf"'), "writes carry the CSRF token");
  // Applied/removed covers bust the cached tile image.
  assert.ok(app.includes("COVER_BUST.set(id"), "apply/remove busts the image cache");
  assert.ok(app.includes("coverImgSrc(game)"), "tiles use the bustable source");
});

test("machines screen: strings in both languages, endpoint and writes wired (#7 slice 1)", () => {
  for (const lang of ["en", "pt-BR"]) {
    const { t } = I18n.createTranslator(lang);
    for (const key of ["nav.machines", "title.machines", "machines.title", "machines.hint", "machines.empty", "machines.allSystems", "machines.custom", "machines.save", "machines.clear", "machines.saved", "machines.cleared", "machines.failed"]) {
      assert.notEqual(t(key), key, `${lang} has ${key}`);
      assert.ok(t(key).trim().length > 0, `${lang}.${key} is not empty`);
    }
  }
  assert.equal(I18n.createTranslator("en").t("machines.save"), "Save for this machine");
  assert.equal(I18n.createTranslator("pt-BR").t("machines.save"), "Salvar para esta máquina");
  const dir = dirname(fileURLToPath(import.meta.url));
  const app = readFileSync(join(dir, "..", "app.js"), "utf8");
  const css = readFileSync(join(dir, "..", "style.css"), "utf8");
  assert.ok(app.includes('link("#/machines", "machines", "gamepad")'), "nav entry present");
  assert.ok(app.includes('r === "machines"'), "route present");
  assert.ok(app.includes('fetch("/admin/api/machines")'), "machines endpoint consumed");
  assert.ok(app.includes('"/admin/api/machines/" + encodeURIComponent(id) + "/systems"'), "per-machine endpoint used");
  assert.ok(app.includes('machinesWrite(id, "PUT"'), "save writes with PUT");
  assert.ok(app.includes('machinesWrite(id, "DELETE"'), "clear writes with DELETE");
  assert.ok(app.includes('"x-admin-csrf": csrfToken()') || app.includes('"x-admin-csrf"'), "writes carry the CSRF token");
  assert.ok(app.includes("data-machine-save"), "save button present");
  assert.ok(app.includes("data-machine-clear"), "clear button present");
  assert.ok(app.includes("machines.allSystems"), "allow-all state labeled, never shown as a restriction");
  assert.ok(css.includes(".mach-systems"), "toggle row styled");
  assert.ok(css.includes(".machlist"), "machine list styled");
});

test("#180 provider status lines are localized in both languages with env vars in code style", () => {
  for (const lang of ["en", "pt-BR"]) {
    for (const key of [
      "sources.detail.wikidataOn", "sources.detail.wikidataOff",
      "sources.detail.libretroOn", "sources.detail.libretroOff",
      "sources.detail.hasheousOn", "sources.detail.hasheousOff",
    ]) {
      assert.notEqual(I18n.createTranslator(lang).t(key), key, `${lang} has ${key}`);
      assert.ok(I18n.createTranslator(lang).t(key).trim().length > 0, `${lang}.${key} not empty`);
    }
  }
  const wikidataOffPt = I18n.providerDetail({ id: "wikidata", enabled: false }, "pt-BR");
  assert.match(wikidataOffPt, /^Desativada\. Para ativar, inicie o servidor com RETRO_HUB_METADATA_ONLINE=1\.$/);
  assert.ok(!/Disabled|to enable/.test(wikidataOffPt), "pt-BR does not fall back to English server text");
  assert.match(I18n.providerDetail({ id: "wikidata", enabled: false }, "en"), /^Off\. To enable, start the server with RETRO_HUB_METADATA_ONLINE=1\.$/);
  assert.match(I18n.providerDetail({ id: "libretro", enabled: false }, "pt-BR"), /RETRO_HUB_METADATA_KEYLESS=1/);
  assert.match(I18n.providerDetail({ id: "hasheous", enabled: false }, "en"), /RETRO_HUB_METADATA_KEYLESS=1/);
  assert.match(I18n.providerDetail({ id: "wikidata", enabled: true }, "pt-BR"), /^Ativada\./);
  assert.equal(
    I18n.providerDetail({ id: "unknown", enabled: false, status: "Not wired up on this server" }, "pt-BR"),
    "Not wired up on this server",
    "unknown providers fall back to the raw server status",
  );
  const app = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "app.js"), "utf8");
  assert.ok(app.includes("I18n.providerDetail ? I18n.providerDetail(pr, LANG)"), "Sources uses the localized detail helper");
  assert.ok(app.includes('replace(/(RETRO_HUB_[A-Z0-9_]+(?:=[A-Za-z0-9_]+)?)/g, "<code>$1</code>")'), "env var names are wrapped in code markup");
  assert.ok(!app.includes("esc(pr.status || t(badgeKey))"), "raw English server status is never shown directly for known providers");
});

test("#180 cover picker uses a hidden native input, localized button and filename", () => {
  for (const lang of ["en", "pt-BR"]) {
    assert.notEqual(I18n.createTranslator(lang).t("cover.choose"), "cover.choose", `${lang} cover.choose`);
    assert.notEqual(I18n.createTranslator(lang).t("cover.noFileChosen"), "cover.noFileChosen", `${lang} cover.noFileChosen`);
  }
  const dir = dirname(fileURLToPath(import.meta.url));
  const app = readFileSync(join(dir, "..", "app.js"), "utf8");
  const css = readFileSync(join(dir, "..", "style.css"), "utf8");
  assert.ok(app.includes('id="cover-file" hidden accept="image/png,image/jpeg,image/webp"'), "native input is hidden");
  assert.ok(app.includes('id="cover-choose"'), "localized choose button present");
  assert.ok(app.includes('id="cover-file-name"'), "localized filename slot present");
  assert.ok(app.includes('t("cover.choose")') && app.includes('t("cover.noFileChosen")'), "button and empty filename use the translation table");
  assert.ok(app.includes('e.target.closest("#cover-choose")') && app.includes("input.click()"), "button opens the hidden file picker");
  assert.ok(app.includes('e.target.id !== "cover-file"') && app.includes("file.name"), "change handler shows the chosen filename");
  assert.ok(css.includes(".cover-filename"), "filename row styled");
});

test("#180 auth pages switch language visibly, persist it and validate inline with localized copy", () => {
  const dir = dirname(fileURLToPath(import.meta.url));
  const login = readFileSync(join(dir, "..", "login.html"), "utf8");
  const setup = readFileSync(join(dir, "..", "setup.html"), "utf8");
  const auth = readFileSync(join(dir, "..", "auth.js"), "utf8");
  const app = readFileSync(join(dir, "..", "app.js"), "utf8");
  const css = readFileSync(join(dir, "..", "style.css"), "utf8");
  for (const [page, html] of [["login", login], ["setup", setup]]) {
    assert.ok(html.includes('novalidate'), `${page} disables native validation bubbles`);
    assert.ok(html.includes('data-set-lang="en"') && html.includes('data-set-lang="pt-BR"'), `${page} has a visible language switch`);
    assert.ok(html.includes('class="auth-bar"') && html.includes('class="brand auth-brand"'), `${page} shares the admin brand lockup`);
    assert.ok(html.includes('data-i18n-aria-label="nav.language"'), `${page} localizes the language group label`);
  }
  assert.ok(login.includes('id="auth-notice"'), "login has a notice slot for the exists redirect");
  assert.ok(login.includes('id="register-hint"') && login.includes('auth-alt'), "register hint can be hidden and has separated spacing");
  assert.ok(login.includes('data-i18n="auth.loginHeading"'), "login heading uses its own key");
  for (const key of ["auth.loginHeading", "auth.noticeAccountExists", "auth.errorPasswordRequired"]) {
    for (const lang of ["en", "pt-BR"]) {
      assert.notEqual(I18n.createTranslator(lang).t(key), key, `${lang} has ${key}`);
    }
  }
  assert.ok(auth.includes("I18n.readStoredLang()") && auth.includes("I18n.saveLang(next)"), "auth pages share the stored language");
  assert.ok(auth.includes("data-i18n-aria-label") && auth.includes("[data-set-lang]"), "auth language switch updates labels and pressed state");
  assert.ok(auth.includes("auth.errorPasswordShort") && auth.includes("[...password].length < 5"), "short password is rejected inline in the page language");
  assert.ok(auth.includes("auth.errorPasswordRequired"), "empty login password gets a localized inline error");
  assert.ok(auth.includes("auth.noticeAccountExists") && auth.includes('query.get("notice") === "exists"'), "setup bounce explains the existing account");
  assert.ok(auth.includes("registerHint.hidden"), "notice only shows when the server hid the register hint");
  assert.ok(auth.includes('field.setAttribute("aria-invalid", "true")') || auth.includes('setAttribute("aria-invalid", "true")'), "invalid fields are marked for assistive tech");
  // Header switch + persistence helpers in the SPA.
  assert.ok(app.includes("data-set-lang") && app.includes("setAdminLanguage"), "admin header carries the language switch");
  assert.ok(app.includes("I18n.saveLang(lang)") && app.includes("I18n.readStoredLang"), "SPA remembers the chosen language");
  assert.ok(app.includes("stripLangOverride") && app.includes("captureMetaDraft"), "switching drops ?lang= and preserves unsaved metadata edits");
  assert.ok(css.includes(".auth-card { width: min(500px") && css.includes(".auth-alt { margin: 20px 0 0;"), "auth card is wider with hint spacing");
  // localStorage helpers round-trip and ignore bad values.
  const store = new Map();
  globalThis.localStorage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => { store.set(k, String(v)); },
  };
  try {
    assert.equal(I18n.readStoredLang(), "");
    I18n.saveLang("pt-BR");
    assert.equal(store.get("retro-hub.admin.language"), "pt-BR");
    assert.equal(I18n.readStoredLang(), "pt-BR");
    I18n.saveLang("en");
    assert.equal(I18n.readStoredLang(), "en");
    store.set("retro-hub.admin.language", "bogus");
    assert.equal(I18n.readStoredLang(), "");
  } finally {
    delete globalThis.localStorage;
  }
});

test("#179 Metadata tab leads with Edit details and Cover; Files holds file info; provenance is folded", () => {
  const dir = dirname(fileURLToPath(import.meta.url));
  const app = readFileSync(join(dir, "..", "app.js"), "utf8");
  const css = readFileSync(join(dir, "..", "style.css"), "utf8");
  const metaFn = app.slice(app.indexOf("function metadataBody(game, detail) {"), app.indexOf("function pGame(id, tab) {"));
  const editIdx = metaFn.indexOf('t("meta.editTitle")');
  const coverIdx = metaFn.indexOf('t("cover.sectionTitle")');
  const provIdx = metaFn.indexOf('t("meta.provenanceSources")');
  assert.ok(editIdx >= 0 && coverIdx > editIdx && provIdx > coverIdx, "Edit details leads, then Cover, then the folded provenance/sources");
  assert.ok(metaFn.includes('<details class="disclosure"><summary>'), "provenance and sources live in a disclosure");
  assert.ok(!metaFn.includes('t("meta.fileInfo")') && !metaFn.includes('t("meta.hashes")') && !metaFn.includes('t("meta.verification")'), "no duplicated file info/hashes on Metadata");
  const infoFn = app.slice(app.indexOf("function fileInfoSections(game, detail) {"), app.indexOf("function filesBody(game, detail, failed) {"));
  assert.ok(infoFn.includes('t("meta.fileInfo")') && infoFn.includes('t("meta.hashes")') && infoFn.includes('t("meta.verification")'), "file info/hashes/verification live in the Files tab helper");
  assert.ok(app.slice(app.indexOf("function filesBody(game, detail, failed) {"), app.indexOf("// Verification means")).includes("fileInfoSections(game, detail)"), "Files tab renders the file info sections");
  const editFn = app.slice(app.indexOf("function overrideEditHTML(game) {"), app.indexOf("function kvRow(labelKey, valueHTML) {"));
  assert.ok(editFn.indexOf("meta-edit-bar") < editFn.indexOf("meta-edit-grid"), "save bar is at the top of the edit block");
  assert.ok(editFn.indexOf("meta-edit-save") < editFn.indexOf("meta-edit-title"), "Save details is visible before the text fields");
  assert.ok(css.includes(".meta-edit-grid") && css.includes(".disclosure > summary") && css.includes(".meta.fileinfo"), "edit grid, disclosure and file info styles exist");
});

test("#184 admin polish: H1 focus, platform tab dead end removed, machines empty state, compact 1280 home", () => {
  const dir = dirname(fileURLToPath(import.meta.url));
  const app = readFileSync(join(dir, "..", "app.js"), "utf8");
  const css = readFileSync(join(dir, "..", "style.css"), "utf8");
  assert.ok(css.includes('h1[tabindex="-1"]:focus, h1[tabindex="-1"]:focus-visible { outline: none; }'), "programmatic H1 focus shows no outline");
  assert.ok(!app.includes("settingsBody") && !app.includes("platform.settings"), "dead-end platform Settings tab and body are gone");
  assert.ok(!app.includes("/settings"), "no platform settings links remain");
  assert.ok(app.includes("function pPlatform(id)") && app.includes("pPlatform(p[1])"), "platform route ignores legacy /settings and shows the library");
  for (const lang of ["en", "pt-BR"]) {
    for (const key of ["machines.emptyTitle", "machines.emptyHint"]) {
      assert.notEqual(I18n.createTranslator(lang).t(key), key, `${lang} has ${key}`);
    }
  }
  assert.ok(app.includes('t("machines.emptyTitle")') && app.includes('t("machines.emptyHint")') && app.includes('class="empty machines-empty"'), "Machines empty state has title + hint");
  assert.ok(app.includes('class="empty-ico"'), "Machines empty state carries an icon");
  assert.ok(css.includes(".empty-ico") && css.includes(".empty p"), "empty state icon and hint styled");
  const compact = css.slice(css.indexOf("@media (min-width: 900px) and (max-height: 800px)"), css.indexOf("/* Per-system hues"));
  assert.ok(compact.includes(".ptiles { grid-template-columns: repeat(4, minmax(0, 1fr));"), "short desktop screens use a 4-column platform grid (no 6+1 orphan)");
  assert.ok(compact.includes(".ptile { min-height: 156px;"), "compact platform tiles keep the recent row above the fold");
  assert.ok(compact.includes(".ptile .n.attn { white-space: nowrap; }"), "attention text stays on one line in compact cards");
});
