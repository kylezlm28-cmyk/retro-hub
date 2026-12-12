// Unit tests for the admin S1 pure helpers (server/admin/i18n.js
// and server/admin/logic.js).
// Run: node --test server/admin/tests/admin.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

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

test("letterOf buckets titles for the letter rail", () => {
  assert.equal(Logic.letterOf("Halo-ish"), "H");
  assert.equal(Logic.letterOf("The Legend"), "L", "leading article is skipped");
  assert.equal(Logic.letterOf("1942"), "#");
});
