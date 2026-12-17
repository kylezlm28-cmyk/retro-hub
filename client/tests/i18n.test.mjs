// First-access pairing translations (issue #158): pt-BR and en.
// Run: node --test client/tests/i18n.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const require = createRequire(import.meta.url);
const I18n = require("../src/i18n.js");
const here = dirname(fileURLToPath(import.meta.url));
const html = readFileSync(join(here, "..", "src", "index.html"), "utf8");

test("en and pt-BR pairing strings have the same keys, none empty", () => {
  const en = Object.keys(I18n.STRINGS.en).sort();
  const pt = Object.keys(I18n.STRINGS["pt-BR"]).sort();
  assert.deepEqual(pt, en);
  for (const lang of ["en", "pt-BR"]) {
    for (const [key, value] of Object.entries(I18n.STRINGS[lang])) {
      assert.ok(String(value).trim().length > 0, `${lang}.${key} is empty`);
    }
  }
});

test("language detection picks pt-BR, en or an explicit ?lang override", () => {
  assert.equal(I18n.detectLang("", ["pt-BR", "en"]), "pt-BR");
  assert.equal(I18n.detectLang("", ["pt"]), "pt-BR");
  assert.equal(I18n.detectLang("", ["de-DE", "en-US"]), "en");
  assert.equal(I18n.detectLang("", []), "en");
  assert.equal(I18n.detectLang("?lang=pt-BR", ["en-US"]), "pt-BR");
  assert.equal(I18n.detectLang("?lang=en", ["pt-BR"]), "en");
  assert.equal(I18n.normalizeLang("pt_BR"), "pt-BR");
  assert.equal(I18n.normalizeLang("fr"), "en");
});

test("t interpolates values and falls back to English then the key", () => {
  I18n.setLang("pt-BR");
  assert.match(I18n.t("pairing.error.unreachable", { url: "http://192.168.2.4:8080" }), /http:\/\/192\.168\.2\.4:8080/);
  I18n.setLang("en");
  assert.equal(I18n.t("pairing.error.server", { code: " (500)" }), "The server answered with an error (500). Try again in a moment.");
  assert.equal(I18n.t("no.such.key"), "no.such.key");
  assert.equal(I18n.t("pairing.title"), "Connect to your server");
});

test("every static data-i18n key in index.html exists in both tables (#158)", () => {
  const keys = new Set();
  for (const attr of ["data-i18n", "data-i18n-placeholder", "data-i18n-label", "data-i18n-help"]) {
    for (const match of html.matchAll(new RegExp(`${attr}="([^"]+)"`, "g"))) keys.add(match[1]);
  }
  assert.ok(keys.size > 20, "pairing/settings markup carries translatable keys");
  for (const key of keys) {
    for (const lang of ["en", "pt-BR"]) {
      assert.notEqual(I18n.STRINGS[lang][key], undefined, `${lang} is missing ${key}`);
      assert.ok(String(I18n.STRINGS[lang][key]).trim().length > 0, `${lang}.${key} is empty`);
    }
  }
  // Pairing screen keys used dynamically by app.js exist too.
  for (const key of [
    "pairing.submit.busy",
    "pairing.manual.submit",
    "pairing.manual.busy",
    "pairing.error.url.required",
    "pairing.error.code.required",
    "pairing.error.expired",
    "pairing.error.locked",
    "pairing.error.server",
    "server.online",
    "server.notPaired",
    "server.pairing",
    "settings.paired",
    "settings.notPaired",
    "repair.title",
    "repair.confirm",
  ]) {
    for (const lang of ["en", "pt-BR"]) {
      assert.notEqual(I18n.STRINGS[lang][key], undefined, `${lang} is missing ${key}`);
    }
  }
});

test("pairing screen copy is in English markup with pt-BR and en table entries", () => {
  assert.equal(I18n.STRINGS.en["pairing.title"], "Connect to your server");
  assert.equal(I18n.STRINGS["pt-BR"]["pairing.title"], "Conecte-se ao seu servidor");
  assert.equal(I18n.STRINGS.en["pairing.submit"], "Pair and open library");
  assert.equal(I18n.STRINGS["pt-BR"]["pairing.submit"], "Parear e abrir a biblioteca");
  assert.equal(I18n.STRINGS.en["pairing.step2"], "The server shows an 8-digit pairing code, like 4821-7730.");
  assert.equal(I18n.STRINGS["pt-BR"]["pairing.step2"], "O servidor mostra um código de pareamento de 8 dígitos, como 4821-7730.");
});
