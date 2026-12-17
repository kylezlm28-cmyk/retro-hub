// Unit tests for the pairing-screen translations (client/src/i18n.js).
// Run: node --test client/tests/i18n.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const I18n = require("../src/i18n.js");

test("language detection: pt-BR and en, English fallback, ?lang override (#158)", () => {
  assert.equal(I18n.detectLang("", ["pt-BR"]), "pt-BR");
  assert.equal(I18n.detectLang("", ["pt", "en-US"]), "pt-BR");
  assert.equal(I18n.detectLang("", ["en-US", "pt-BR"]), "en", "first preferred language wins");
  assert.equal(I18n.detectLang("", ["de-DE", "pt-BR"]), "pt-BR", "Portuguese still matches when German is first");
  assert.equal(I18n.detectLang("", ["de-DE", "fr-FR"]), "en", "other languages fall back to English");
  assert.equal(I18n.detectLang("", ["es-ES"]), "en");
  assert.equal(I18n.detectLang("", []), "en");
  assert.equal(I18n.detectLang("?lang=pt-BR", ["en-US"]), "pt-BR", "query override wins");
  assert.equal(I18n.detectLang("?lang=pt", ["en-US"]), "pt-BR");
  assert.equal(I18n.detectLang("?lang=en", ["pt-BR"]), "en");
  assert.equal(I18n.detectLang("?lang=xx", ["pt-BR"]), "en", "unknown override falls back to English");
});

test("both languages define the same keys and no value is empty (#158)", () => {
  const en = Object.keys(I18n.STRINGS.en).sort();
  const pt = Object.keys(I18n.STRINGS["pt-BR"]).sort();
  assert.deepEqual(pt, en, "pt-BR covers every English key");
  for (const lang of I18n.LANGS) {
    for (const key of en) {
      assert.ok(String(I18n.STRINGS[lang][key]).trim().length > 0, `${lang}.${key} is not empty`);
    }
  }
  // Every error state the screen can show exists in both languages.
  for (const key of [
    "pairing.error.url.required", "pairing.error.url.invalid",
    "pairing.error.code.required", "pairing.error.code.invalid",
    "pairing.error.manual.required", "pairing.error.manual.rejected",
    "pairing.error.expired", "pairing.error.locked", "pairing.error.unreachable",
    "pairing.error.unavailable", "pairing.error.server", "pairing.error.unknown",
  ]) {
    assert.ok(en.includes(key), `${key} exists`);
  }
});

test("on-screen keyboard labels cover the action keys and legend, both languages (#158)", () => {
  for (const key of ["osk.delete", "osk.clear", "osk.done", "osk.shift", "osk.space", "osk.cancel", "osk.insertSpace", "osk.doneKbd"]) {
    assert.ok(I18n.STRINGS.en[key] && I18n.STRINGS["pt-BR"][key], `${key} in both languages`);
  }
  assert.ok(!I18n.STRINGS["pt-BR"]["osk.done"].includes(" "), "Done key label stays one short word");
});

test("t() interpolates variables and falls back to English (#158)", () => {
  I18n.setLang("en");
  assert.equal(I18n.t("pairing.card"), "Pair this PC");
  assert.equal(
    I18n.t("pairing.error.unreachable", { url: "http://192.168.2.4:8080" }),
    "Cannot reach the server at http://192.168.2.4:8080. Check that the address is right and the server is on.",
  );
  I18n.setLang("pt-BR");
  assert.equal(I18n.t("pairing.card"), "Parear este PC");
  assert.match(I18n.t("pairing.title"), /^Conecte-se ao\nseu servidor$/);
  assert.match(I18n.t("pairing.error.unreachable", { url: "http://x:3000" }), /^Não foi possível alcançar o servidor em http:\/\/x:3000\./);
  assert.equal(I18n.t("missing.key"), "missing.key");
  assert.equal(I18n.setLang("fr-FR"), "en", "unsupported language normalizes to English");
});

test("both step 2 hints keep the code example on one line (non-breaking hyphen) (#158)", () => {
  for (const lang of I18n.LANGS) {
    const step = I18n.STRINGS[lang]["pairing.step2"];
    assert.ok(step.includes("4821\u20117730"), `${lang} example uses a non-breaking hyphen`);
    assert.ok(!/4821-7730/.test(step), `${lang} example has no breakable hyphen`);
  }
});
